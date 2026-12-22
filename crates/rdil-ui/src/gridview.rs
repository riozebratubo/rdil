//! GridView and MasonryView (dil_view.h): a ListView of cells, and a staggered grid of
//! cards. DIL derives them from ListView; their placing is the view's own (listview.rs),
//! chosen by [`Shape`], and these make one.
//!
//! GridView: FlowLeftToRight fills lines across a vertical view; FlowTopToBottom fills
//! columns down a horizontal one. Cells are `cell_width` by `cell_height` px, 100 dp each
//! when not written. No sections; keys move a cell along a line and a line across them.
//!
//! MasonryView: `columns` columns of equal width, `column_spacing` px apart, each row
//! placed under the column that is shortest when its turn comes, its height its own.
//! Vertical only. The delegate is given the column's width. No sections; the keys move a
//! row at a time.

use crate::item::{ItemId, Tree};
use crate::listview::{GridFlow, Shape, ViewProps};

impl Tree {
    pub fn create_grid_view(&mut self) -> ItemId {
        self.create_list_view(ViewProps { shape: Shape::Grid { cell_width: -1.0, cell_height: -1.0, flow: GridFlow::LeftToRight }, ..ViewProps::default() })
    }

    pub fn create_masonry_view(&mut self) -> ItemId {
        self.create_list_view(ViewProps { shape: Shape::Masonry { columns: 2, column_spacing: 0.0 }, ..ViewProps::default() })
    }
}
