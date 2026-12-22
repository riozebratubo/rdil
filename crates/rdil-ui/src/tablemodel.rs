//! A table's cells, when they come from native code (dil_table.h's `TableModelBase` and
//! `TableModel<Cell>`): rows and columns of Cell. Rows are announced as any model's are --
//! inserted, removed, moved, changed -- and a change to the columns is a reset.
//!
//! As a row model (model.rs, D34), it is kept in the [`Cx`] and named by a typed
//! [`TableModelId`] (D38); it has an arena of its own, and what follows it reads its log.

use crate::Cx;
use crate::model::ModelLog;
use rdil_core::Idx;
use std::any::Any;
use std::marker::PhantomData;

/// What native code writes for a table of its own.
pub trait TableModel<Cell>: 'static {
    /// How many rows.
    fn count(&self) -> i32;
    fn column_count(&self) -> i32;
    /// `row` is in 0..count(), `column` in 0..column_count(): what asks checks before it
    /// does.
    fn cell(&self, row: i32, column: i32) -> &Cell;
    /// What a header view shows for a column, or for a row: its number, unless the model
    /// says otherwise.
    fn column_title(&self, column: i32) -> String {
        column.to_string()
    }
    fn row_title(&self, row: i32) -> String {
        row.to_string()
    }
}

/// A model with its own type still reachable, for what changes it.
trait TableDyn<Cell>: TableModel<Cell> {
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

impl<Cell: 'static, M: TableModel<Cell>> TableDyn<Cell> for M {
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// One table model in the context.
pub struct TableModelEntry {
    log: ModelLog,
    /// a `Box<dyn TableDyn<Cell>>`
    cells: Box<dyn Any>,
}

impl std::fmt::Debug for TableModelEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TableModelEntry").field("log", &self.log).finish()
    }
}

/// A table model of the context, by its cell type.
pub struct TableModelId<Cell> {
    idx: Idx<TableModelEntry>,
    _cell: PhantomData<fn() -> Cell>,
}

impl<Cell> Clone for TableModelId<Cell> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<Cell> Copy for TableModelId<Cell> {}
impl<Cell> PartialEq for TableModelId<Cell> {
    fn eq(&self, o: &Self) -> bool {
        self.idx == o.idx
    }
}
impl<Cell> Eq for TableModelId<Cell> {}
impl<Cell> std::fmt::Debug for TableModelId<Cell> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TableModelId({:#x})", self.idx.to_bits())
    }
}

impl<Cell> TableModelId<Cell> {
    /// What a [`crate::model::ModelQueue`] follows it as: never 0, which is "no model",
    /// and never a row model's name (the top bit).
    pub fn name(self) -> u64 {
        self.idx.to_bits().wrapping_add(1) ^ (1 << 63)
    }
}

/// What a queue follows a table model property's value as (0: none).
pub fn table_model_name<Cell>(m: Option<TableModelId<Cell>>) -> u64 {
    m.map_or(0, |m| m.name())
}

impl Cx {
    pub fn add_table_model<Cell: 'static, M: TableModel<Cell>>(&mut self, m: M) -> TableModelId<Cell> {
        let cells: Box<dyn TableDyn<Cell>> = Box::new(m);
        TableModelId { idx: self.table_models.insert(TableModelEntry { log: ModelLog::new(), cells: Box::new(cells) }), _cell: PhantomData }
    }

    /// The model is gone: what followed it has no rows from now on.
    pub fn remove_table_model<Cell>(&mut self, id: TableModelId<Cell>) {
        if self.table_models.remove(id.idx).is_some() {
            self.tree.want_next_frame();
        }
    }

    fn table_dyn<Cell: 'static>(&self, m: Option<TableModelId<Cell>>) -> Option<&dyn TableDyn<Cell>> {
        self.table_models.get(m?.idx)?.cells.downcast_ref::<Box<dyn TableDyn<Cell>>>().map(|b| &**b)
    }

    /// How many rows; none when there is no model.
    pub fn table_row_count<Cell: 'static>(&self, m: Option<TableModelId<Cell>>) -> i32 {
        self.table_dyn(m).map_or(0, |m| m.count())
    }

    pub fn table_column_count<Cell: 'static>(&self, m: Option<TableModelId<Cell>>) -> i32 {
        self.table_dyn(m).map_or(0, |m| m.column_count())
    }

    pub fn table_cell_ref<Cell: 'static>(&self, m: Option<TableModelId<Cell>>, row: i32, column: i32) -> Option<&Cell> {
        let m = self.table_dyn(m)?;
        (row >= 0 && row < m.count() && column >= 0 && column < m.column_count()).then(|| m.cell(row, column))
    }

    /// Cell (row, column), or a default one when there is none (DIL's `cell_at`).
    pub fn table_cell<Cell: Clone + Default + 'static>(&self, m: Option<TableModelId<Cell>>, row: i32, column: i32) -> Cell {
        self.table_cell_ref(m, row, column).cloned().unwrap_or_default()
    }

    pub fn table_column_title<Cell: 'static>(&self, m: Option<TableModelId<Cell>>, column: i32) -> String {
        self.table_dyn(m).map_or_else(|| column.to_string(), |m| m.column_title(column))
    }

    pub fn table_row_title<Cell: 'static>(&self, m: Option<TableModelId<Cell>>, row: i32) -> String {
        self.table_dyn(m).map_or_else(|| row.to_string(), |m| m.row_title(row))
    }

    /// What the model has said, for what follows it; None when it is gone.
    pub fn table_model_log<Cell>(&self, m: Option<TableModelId<Cell>>) -> Option<&ModelLog> {
        self.table_models.get(m?.idx).map(|e| &e.log)
    }

    /// Moves with every notice (0 for no model).
    pub fn table_model_revision<Cell>(&self, m: Option<TableModelId<Cell>>) -> u32 {
        self.table_model_log(m).map_or(0, |l| l.revision())
    }

    /// Changes the model, as the type it was made as: `f` is handed the model and its log
    /// to say what it did. A frame is asked for when it said anything. None when the model
    /// is gone or is of another type.
    pub fn with_table_model<Cell: 'static, M: TableModel<Cell>, R>(&mut self, id: TableModelId<Cell>, f: impl FnOnce(&mut M, &mut ModelLog) -> R) -> Option<R> {
        let e = self.table_models.get_mut(id.idx)?;
        let was = e.log.end();
        let cells = e.cells.downcast_mut::<Box<dyn TableDyn<Cell>>>()?;
        let m = cells.as_any_mut().downcast_mut::<M>()?;
        let r = f(m, &mut e.log);
        if e.log.end() != was {
            self.tree.want_next_frame();
        }
        Some(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ModelOp, ModelQueue};

    struct Times(i32);

    impl TableModel<i32> for Times {
        fn count(&self) -> i32 {
            self.0
        }
        fn column_count(&self) -> i32 {
            2
        }
        fn cell(&self, row: i32, column: i32) -> &i32 {
            const N: [i32; 8] = [0, 1, 2, 3, 4, 5, 6, 7];
            &N[(row * 2 + column) as usize]
        }
    }

    #[test]
    fn cells_are_read_and_changes_are_logged() {
        let mut cx = Cx::manual();
        let id = cx.add_table_model(Times(2));
        let mut q = ModelQueue::default();
        q.follow(id.name(), cx.table_model_log(Some(id)));
        q.clear();
        cx.with_table_model(id, |m: &mut Times, log| {
            m.0 = 3;
            log.inserted(2, 2);
        });
        q.pull(cx.table_model_log(Some(id)).unwrap());
        assert_eq!(q.ops(), [ModelOp::insert(2, 2)]);
        assert_eq!((cx.table_row_count(Some(id)), cx.table_column_count(Some(id)), cx.table_cell(Some(id), 2, 1), cx.table_cell(Some(id), 9, 0)), (3, 2, 5, 0));
        assert_eq!(cx.table_column_title(Some(id), 1), "1");
        cx.remove_table_model(id);
        assert_eq!(cx.table_row_count(Some(id)), 0);
    }
}
