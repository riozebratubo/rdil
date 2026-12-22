//! The Request and Query elements (dil_emit.cpp's request_call / query_call,
//! request_members, request_result_read / qry_result_reads and the field bindings),
//! against rdil-net's req::Node or rdil-sql's qry::Node and the struct rdilc's .req or .qry
//! emitter wrote for the block it names. The two work alike: a run() is a send().
//!
//! Beside each Request the component (or the copy it is written in) keeps three members:
//! `dil_reqN`, the node the polled reads (busy, progress, failure, ...) come from;
//! `dil_reqNq`, the typed request its field bindings write into; `dil_reqNr`, the last
//! answer, which `result.<member>` reads. send() hands rdil-net a completion that pushes
//! the answer, with the number begin() gave it, onto the component's `dil_landed`, and
//! marks the wake; poll_scroll takes it from there: a number that is not the node's any
//! more (a cancel(), a second send(), a copy gone) is dropped, anything else settles the
//! node and runs onFinished or onFailed (DIL's tick, a frame later as there).

use super::{Ek, Emitter};
use crate::ast::{Element, Expr, HandlerKind};
use crate::req::ast::{ReqCatalogEntry, ReqType};
use crate::sema::info::Info;
use std::fmt::Write as _;

impl<'a> Emitter<'a> {
    /// A Request or a Query: an element with a node, an answer queue and handlers.
    pub(super) fn is_request(e: &Element) -> bool {
        e.instance_of.is_none() && (e.kind == "Request" || e.kind == "Query")
    }

    fn is_query(e: &Element) -> bool {
        e.kind == "Query"
    }

    fn query_entry(&self, e: &Element) -> Option<&crate::qry::ast::QryCatalogEntry> {
        let cat = self.opt.queries.as_ref()?;
        cat.entries.get(e.qry?.idx())
    }

    /// `crate::qry::Elems::CountNotes`: the glue's `qry` module re-exports every .qry's.
    fn query_class(&self, e: &Element) -> Option<String> {
        let ent = self.query_entry(e)?;
        let q = ent.q();
        Some(if q.group.is_empty() { format!("crate::{}::{}", ent.ns, q.name) } else { format!("crate::{}::{}::{}", ent.ns, q.group, q.name) })
    }

    fn node_class(e: &Element) -> &'static str {
        if Self::is_query(e) { "rdil_sql::qry::Node" } else { "rdil_net::req::Node" }
    }

    fn element_class(&self, e: &Element) -> Option<String> {
        if Self::is_query(e) { self.query_class(e) } else { self.request_class(e) }
    }

    fn request_entry(&self, e: &Element) -> Option<&ReqCatalogEntry> {
        let cat = self.opt.requests.as_ref()?;
        cat.entries.get(e.req?.0 as usize)
    }

    /// `crate::req::GetOk`: the glue's `req` module re-exports every .req's structs.
    fn request_class(&self, e: &Element) -> Option<String> {
        let ent = self.request_entry(e)?;
        Some(format!("crate::{}::{}", ent.ns, ent.block().name))
    }

    pub(super) fn request_var(e: &Element) -> String {
        format!("dil_req{}", e.index)
    }

    fn requests(&self, info: &Info) -> Vec<&'a Element> {
        info.elements.iter().map(|&id| self.el(id)).filter(|e| Self::is_request(e)).collect()
    }

    pub(super) fn has_requests(&self, info: &Info) -> bool {
        info.elements.iter().any(|&id| Self::is_request(self.el(id)))
    }

    fn request_members(&self, e: &Element, init: bool, ind: &str) -> String {
        let Some(cls) = self.element_class(e) else { return String::new() };
        let v = Self::request_var(e);
        if init {
            format!("{ind}{v}: Default::default(),\n{ind}{v}q: Default::default(),\n{ind}{v}r: Default::default(),\n")
        } else {
            format!("{ind}{v}: {},\n{ind}{v}q: {cls},\n{ind}{v}r: {cls}Result,\n", Self::node_class(e))
        }
    }

    pub(super) fn request_fields(&self, o: &mut String, info: &Info) {
        for e in self.requests(info).into_iter().filter(|e| e.owning_repeat.is_none()) {
            o.push_str(&self.request_members(e, false, "    "));
        }
        if self.has_requests(info) {
            let _ = writeln!(o, "    /// the answers that came back, until the next poll: (element, copy owner, number, Result)\n    dil_landed: Rc<std::cell::RefCell<Vec<(usize, u32, u32, Box<dyn std::any::Any>)>>>,");
        }
    }

    pub(super) fn request_inits(&self, o: &mut String, info: &Info) {
        for e in self.requests(info).into_iter().filter(|e| e.owning_repeat.is_none()) {
            o.push_str(&self.request_members(e, true, "            "));
        }
        if self.has_requests(info) {
            let _ = writeln!(o, "            dil_landed: Default::default(),");
        }
    }

    /// A copy's row members for a Request written in its block.
    pub(super) fn copy_request_fields(&self, e: &Element, init: bool) -> String {
        if !Self::is_request(e) {
            return String::new();
        }
        if init { self.request_members(e, true, "            ") } else { self.request_members(e, false, "    ") }
    }

    /// In construct(): it takes no room.
    pub(super) fn request_connect(&self, o: &mut String, e: &Element) {
        if Self::is_request(e) {
            let _ = writeln!(o, "        cx.tree.n({}).no_layout = true;", self.item(e));
        }
    }

    pub(super) fn request_connects(&self, o: &mut String, info: &Info) {
        for e in self.requests(info).into_iter().filter(|e| e.owning_repeat.is_none()) {
            self.request_connect(o, e);
        }
    }

    /// `title: app.newTitle` on a Query: the typed setter the .qry compiled the property
    /// into. An enum is given by its value's name; a name it does not have leaves the
    /// property as it was (DIL: BadField when it runs).
    fn query_prop_write(&self, e: &Element, a: &crate::ast::Assignment, k: Ek) -> Option<String> {
        use crate::qry::ast::QType;
        let (qp, value) = (a.qry_prop?, a.value.as_deref()?);
        let ent = self.query_entry(e)?;
        let p = ent.q().props.get(qp.index as usize)?;
        let v = self.ex(value, k);
        let (scope, var) = (self.object_scope(e), Self::request_var(e));
        let set = |arg: &str| format!("{{ let dil_v = {arg}; {scope}{var}q.set_{}(dil_v); }}", p.name);
        Some(match p.ty.kind {
            QType::Int => set(&format!("({v}) as i64")),
            QType::Real => set(&format!("({v}) as f64")),
            QType::Bool | QType::String => set(&v),
            QType::IntList => set(&format!("({v}).iter().map(|x| *x as i64).collect::<Vec<i64>>()")),
            QType::RealList => set(&format!("({v}).iter().map(|x| *x as f64).collect::<Vec<f64>>()")),
            QType::StringList => set(&format!("({v}).iter().map(|x| x.to_string()).collect::<Vec<String>>()")),
            QType::Enum => format!("{{ let dil_v = {v}; if let Some(dil_e) = <crate::{}::{} as rdil_sql::qry::SqlEnum>::from_name(&dil_v) {{ {scope}{var}q.set_{}(dil_e); }} }}", ent.ns, p.ty.en, p.name),
        })
    }

    /// `who: app.target`: the typed setter the .req compiled the field into.
    pub(super) fn request_field_write(&self, e: &Element, a: &crate::ast::Assignment, k: Ek) -> Option<String> {
        if a.qry_prop.is_some() {
            return self.query_prop_write(e, a, k);
        }
        let (rf, value) = (a.req_field?, a.value.as_deref()?);
        let ent = self.request_entry(e)?;
        let f = ent.block().fields.get(rf.index as usize)?;
        let v = self.ex(value, k);
        let arg = match f.ty {
            ReqType::Int => format!("({v}) as i64"),
            ReqType::Real => format!("({v}) as f64"),
            _ => v,
        };
        Some(format!("{{ let dil_v = {arg}; {}{}q.set_{}(dil_v); }}", self.object_scope(e), Self::request_var(e), f.setter))
    }

    /// The fields whose values are bindings, written again at send(): a handler that wrote
    /// what they read and then sent has not been followed by a recompute yet.
    fn refresh_bound_fields(&self, e: &Element) -> String {
        if e.owning_repeat.is_some() && !self.cur_up.get() {
            return String::new();
        }
        e.props.iter().filter(|a| a.slot >= 0).filter_map(|a| self.request_field_write(e, a, Ek::default())).map(|s| s + " ").collect()
    }

    /// `notes.run()` / `notes.cancel()` (dilc's query_call): on the worker, on the
    /// Database's per-thread connection or the one the app handed over (NotOpen, a frame
    /// later, when it handed none).
    fn query_call(&self, call: &Expr, e: &Element) -> String {
        let (scope, v) = (self.object_scope(e), Self::request_var(e));
        if call.text == "cancel" {
            return format!("{scope}{v}.cancel()");
        }
        let (Some(cls), Some(ent)) = (self.query_class(e), self.query_entry(e)) else { return self.todo("a Query naming no declared query") };
        let who = if e.owning_repeat.is_some() { format!("{scope}owner") } else { "0u32".to_string() };
        let db = ent.file.queries[ent.query].db.and_then(|d| match d {
            crate::qry::ast::QryDbRef::Own(i) => ent.file.databases.get(i).cloned(),
            crate::qry::ast::QryDbRef::Context(..) => self.opt.queries.as_ref().and_then(|c| c.files.iter().flat_map(|f| f.databases.iter()).find(|x| x.has_id && Some(x.id.as_str()) == self.context_db_id(ent)).cloned()),
        });
        let per_thread = db.as_ref().is_some_and(|d| d.connection.set && d.connection.v == "per_thread");
        let dbid = db.as_ref().map_or(String::new(), |d| d.id.clone());
        let push = format!("dil_q.borrow_mut().push(({}usize, dil_who, dil_g, Box::new(std::mem::take(dil_r)))); dil_w.mark();", e.index);
        let start = if per_thread {
            format!("let dil_h = {scope}{v}q.run_async_here(cx, move |_, dil_r: &mut {cls}Result| {{ {push} }}); {scope}{v}.handle = dil_h;")
        } else {
            let msg = format!("the app has handed over no connection for the Database '{dbid}': call {}::{dbid}::use_db(db) after opening it", ent.ns);
            format!(
                "match crate::{}::{dbid}::handed() {{ Some(dil_t) => {{ let dil_h = {scope}{v}q.run_async_on(cx, dil_t, move |_, dil_r: &mut {cls}Result| {{ {push} }}); {scope}{v}.handle = dil_h; }} None => {{ let mut dil_r0 = {cls}Result::default(); rdil_sql::qry::fail_outcome(&mut dil_r0, rdil_sql::qry::Failure::NotOpen, {:?}); let dil_r = &mut dil_r0; {push} }} }}",
                ent.ns, msg
            )
        };
        format!(
            "{{ {}let dil_g = {scope}{v}.begin(); let dil_q = self.dil_landed.clone(); let dil_w = self.st.wake.clone(); let dil_who: u32 = {who}; {start} }}",
            self.refresh_bound_fields(e)
        )
    }

    /// The id of the Database a query of another .qry names.
    fn context_db_id<'e>(&self, ent: &'e crate::qry::ast::QryCatalogEntry) -> Option<&'e str> {
        let q = ent.q();
        match q.db? {
            crate::qry::ast::QryDbRef::Context(..) => Some(q.database.v.as_str()).filter(|s| !s.is_empty()),
            crate::qry::ast::QryDbRef::Own(i) => ent.file.databases.get(i).map(|d| d.id.as_str()),
        }
    }

    /// `result.value` in a handler on a Query: off the last answer.
    pub(super) fn query_result_read(&self, ex: &Expr) -> String {
        use crate::qry::ast::QType;
        let Some(e) = ex.ref_elem.map(|x| self.el(x)) else { return self.todo("a result of no Query") };
        let Some(ent) = self.query_entry(e) else { return self.todo("a result of a Query naming no declared query") };
        let r = format!("{}{}r", self.object_scope(e), Self::request_var(e));
        let Some(rd) = crate::qry::catalog::qry_result_reads(ent.q()).into_iter().find(|x| x.name == ex.text) else { return self.todo(&format!("`result.{}`", ex.text)) };
        let read = crate::qry::emit::qry_result_rust(&rd, &r);
        match rd.ty {
            QType::Int => format!("(({read}) as i32)"),
            QType::Real => format!("(({read}) as f64)"),
            _ => format!("({read})"),
        }
    }

    /// `ok.send()` / `ok.cancel()`.
    pub(super) fn request_call(&self, call: &Expr, e: &Element) -> String {
        if Self::is_query(e) {
            return self.query_call(call, e);
        }
        let (scope, v) = (self.object_scope(e), Self::request_var(e));
        if call.text == "cancel" {
            return format!("{scope}{v}.cancel()");
        }
        let Some(cls) = self.request_class(e) else { return self.todo("a Request naming no declared request") };
        let who = if e.owning_repeat.is_some() { format!("{scope}owner") } else { "0u32".to_string() };
        format!(
            "{{ {}let dil_g = {scope}{v}.begin(); let dil_q = self.dil_landed.clone(); let dil_w = self.st.wake.clone(); let dil_who: u32 = {who}; let dil_p = {scope}{v}.progress_handler(); \
             let dil_h = {scope}{v}q.send(cx, move |_, dil_r: &{cls}Result| {{ dil_q.borrow_mut().push(({}usize, dil_who, dil_g, Box::new(dil_r.clone()))); dil_w.mark(); }}, Some(dil_p)); {scope}{v}.handle = dil_h; }}",
            self.refresh_bound_fields(e),
            e.index
        )
    }

    /// `result.age` in a handler: off the last answer.
    pub(super) fn request_result_read(&self, ex: &Expr) -> String {
        let Some(e) = ex.ref_elem.map(|x| self.el(x)) else { return self.todo("a result of no Request") };
        let Some(ent) = self.request_entry(e) else { return self.todo("a result of a Request naming no declared request") };
        let r = format!("{}{}r", self.object_scope(e), Self::request_var(e));
        let Some(x) = crate::req::sema::req_result_reads(ent.block()).into_iter().find(|x| x.name == ex.text) else { return self.todo(&format!("`result.{}`", ex.text)) };
        let read = if x.member {
            format!("{r}.value.{}", x.cxx)
        } else {
            format!("{r}.{}", x.cxx.replace(".size()", ".len()"))
        };
        match x.ty {
            ReqType::Int => format!("(({read}) as i32)"),
            ReqType::Real => format!("(({read}) as f64)"),
            ReqType::String => format!("{read}.clone()"),
            _ => format!("({read})"),
        }
    }

    /// A polled read: the node's.
    pub(super) fn request_poll(&self, e: &Element, field: &str) -> Option<String> {
        Self::is_request(e).then(|| format!("{}{}.{field}()", self.object_scope(e), Self::request_var(e)))
    }

    /// At the top of poll_scroll: each answer, to its node and its handler.
    pub(super) fn request_drain(&self, o: &mut String, info: &Info) {
        if !self.has_requests(info) {
            return;
        }
        let _ = writeln!(o, "        let dil_all = std::mem::take(&mut *self.dil_landed.borrow_mut());\n        for (dil_at, dil_who, dil_g, dil_r) in dil_all {{\n            moved = true;\n            let _ = dil_who;\n            let mut dil_rr = Some(dil_r);");
        for e in self.requests(info) {
            let Some(cls) = self.element_class(e) else { continue };
            let v = Self::request_var(e);
            let fin = e.handlers.iter().find(|h| h.kind == HandlerKind::Signal && h.rt_field == "on_finished").map(|h| h.index);
            let fail = e.handlers.iter().find(|h| h.kind == HandlerKind::Signal && h.rt_field == "on_failed").map(|h| h.index);
            let body = |row: &str, places: &str| {
                let run = |h: Option<i32>| h.map_or(String::new(), |h| format!("self.h{h}(cx, c, up{places});"));
                format!(
                    "if {row}{v}.current(dil_g) && let Some(Ok(dil_r)) = dil_rr.take().map(|r| r.downcast::<{cls}Result>()) {{ {{ {row}{v}.settle(&dil_r.outcome); let dil_ok = dil_r.success; {row}{v}r = *dil_r; if dil_ok {{ {} }} else {{ {} }} }} }}",
                    run(fin),
                    run(fail)
                )
            };
            let call = match e.owning_repeat.map(|b| self.el(b)) {
                Some(b) => {
                    let places = format!("{}, k{}", self.outer_args(b), b.repeat_index);
                    let row = self.copy_path(b);
                    let inner = body(&row, &places);
                    self.each_copy(e, "self.", &|_| format!("                if {row}owner == dil_who {{\n                    {inner}\n                }}\n"))
                }
                None => format!("                {}\n", body("self.", "")),
            };
            let _ = writeln!(o, "            if dil_at == {}usize {{\n{call}                continue;\n            }}", e.index);
        }
        let _ = writeln!(o, "        }}");
    }

    /// `request_node(n)` / `query_node(n)`: the n-th Request (Query) written outside every
    /// repeated block, for a test (DIL's reach it as a child of the tree).
    pub(super) fn request_accessor(&self, o: &mut String, info: &Info) {
        let own: Vec<&Element> = self.requests(info).into_iter().filter(|e| e.owning_repeat.is_none() && Self::is_query(e)).collect();
        if !own.is_empty() {
            let arms: String = own.iter().enumerate().map(|(i, e)| format!("            {i} => Some(&self.{}),\n", Self::request_var(e))).collect();
            let _ = writeln!(o, "    /// The n-th Query written here (outside any repeated block), as the runtime keeps it.\n    pub fn query_node(&self, n: usize) -> Option<&rdil_sql::qry::Node> {{\n        match n {{\n{arms}            _ => None,\n        }}\n    }}");
        }
        let own: Vec<&Element> = self.requests(info).into_iter().filter(|e| e.owning_repeat.is_none() && !Self::is_query(e)).collect();
        if own.is_empty() {
            return;
        }
        let arms: String = own.iter().enumerate().map(|(i, e)| format!("            {i} => Some(&self.{}),\n", Self::request_var(e))).collect();
        let _ = writeln!(o, "    /// The n-th Request written here (outside any repeated block), as the runtime keeps it.\n    pub fn request_node(&self, n: usize) -> Option<&rdil_net::req::Node> {{\n        match n {{\n{arms}            _ => None,\n        }}\n    }}");
    }
}
