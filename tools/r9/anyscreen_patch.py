# R9: the host's private AnyScreen is rdil-ui's public registry::AnyComponent (the same
# calls), so the preview's world can hand its screen to the host's Natives.
import re
import sys

root = sys.argv[1] if len(sys.argv) > 1 else '.'
p = f'{root}/crates/rdil-host-windows/src/app.rs'
s = open(p, encoding='utf-8').read()
a = s.index('/// The screen, whatever its type.\npub(crate) trait AnyScreen {')
b = s.index('/// What the runtime asked of the host from inside a frame')
s = s[:a] + '''/// The screen, whatever its type (rdil-ui's, which the preview's world uses too).
pub(crate) use rdil_ui::registry::AnyComponent as AnyScreen;

''' + s[b:]
open(p, 'w', encoding='utf-8').write(s)

p = f'{root}/crates/rdil-host-windows/src/windows.rs'
s = open(p, encoding='utf-8').read()
s = s.replace('pub(crate) fn draw(&mut self, cx: &mut Cx, screen: &mut dyn crate::app::AnyScreen,', 'pub fn draw(&mut self, cx: &mut Cx, screen: &mut dyn rdil_ui::registry::AnyComponent,')
s = s.replace('pub(crate) fn dismiss_popups(&self, cx: &mut Cx, screen: &mut dyn crate::app::AnyScreen)', 'pub fn dismiss_popups(&self, cx: &mut Cx, screen: &mut dyn rdil_ui::registry::AnyComponent)')
open(p, 'w', encoding='utf-8').write(s)
