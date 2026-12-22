# R9: single instance, --unregister, associations once per version, the opened file on
# the command line and from a second launch, into the host's app.rs.
import sys

root = sys.argv[1] if len(sys.argv) > 1 else '.'
p = f'{root}/crates/rdil-host-windows/src/app.rs'
s = open(p, encoding='utf-8').read()


def sub(old, new):
    global s
    assert s.count(old) == 1, old[:80]
    s = s.replace(old, new, 1)


sub('''    crate::log::install(&opt, info);
    w::enable_dpi_awareness();
''', '''    crate::log::install(&opt, info);
    // --unregister: the file types taken out again (an uninstaller's), and out
    if opt.unregister {
        crate::instance::unregister_associations(info.id, info.associations);
        return ExitCode::SUCCESS;
    }
    // a second launch of a single-instance app hands its file to the first and goes
    if info.single_instance && !crate::instance::acquire(&main_class(info), info.id, &opt.open_arg) {
        return ExitCode::SUCCESS;
    }
    w::enable_dpi_awareness();
''')

sub('''        crate::drop::install(&mut l.cx.tree, hwnd, None);
''', '''        crate::drop::install(&mut l.cx.tree, hwnd, None);
        // the file types the manifest names: once per version, per user
        if !info.associations.is_empty() && rdil_ui::settings::get_string(&l.cx, "dil.assoc.version", "") != info.version {
            crate::instance::register_associations(info.id, info.name, info.associations, &w::exe_path());
            rdil_ui::settings::set_string(&mut l.cx, "dil.assoc.version", info.version);
        }
''')

sub('''        if !self.first_shown && !self.fit_pending {
            self.first_shown = true;
''', '''        if !self.first_shown && !self.fit_pending {
            self.first_shown = true;
            // a file on the command line ("Open with", a double-click): the app's hook
            if !self.opt.open_arg.is_empty() {
                let abs = w::full_path(&std::mem::take(&mut self.opt.open_arg));
                rdil_ui::screen::deliver_open_file(&mut self.cx, &abs);
            }
''')

sub('''            w::WM_TIMECHANGE => {''', '''            w::WM_COPYDATA => {
                // a second launch's file
                if let Some(path) = m.as_deref().and_then(|m| m.copy_data()).and_then(|(n, d)| crate::instance::copied_file(n, d)) {
                    if !path.is_empty() {
                        rdil_ui::screen::deliver_open_file(&mut self.cx, &path);
                        self.dirty = true;
                    }
                    return Reply::Value(1);
                }
            }
            w::WM_TIMECHANGE => {''')
open(p, 'w', encoding='utf-8').write(s)

p = f'{root}/crates/rdil-host-windows/src/lib.rs'
s = open(p, encoding='utf-8').read()
sub('pub mod screens;\n', 'pub mod screens;\npub mod instance;\n')
open(p, 'w', encoding='utf-8').write(s)
