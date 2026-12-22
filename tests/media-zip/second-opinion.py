# The second opinion on zipwrite-test's archives: Python's zipfile, which
# shares nothing with DIL, lists and tests them (every member's CRC), and
# checks a few members' bytes. Run from the directory zipwrite-test.exe wrote
# into.
import sys
import zipfile

failed = 0


def check(ok, what):
    global failed
    if not ok:
        failed += 1
        print('FAIL', what)


for name in ('zw-plain.zip', 'zw-zip64.zip'):
    with zipfile.ZipFile(name) as z:
        check(z.testzip() is None, name + ' testzip')
        names = z.namelist()
        check(len(names) == 9, name + ' has 9 members, not %d' % len(names))
        check('logs_pictures/12/café ☕.jpg' in names, name + ' keeps the UTF-8 name')
        check('back/slash.txt' in names, name + ' turns a backslash into a slash')
        check(z.getinfo('profiles_pictures/').is_dir(), name + ' has the directory')
        check(z.read('empty.txt') == b'', name + ' empty member')
        check(z.getinfo('noise.bin').compress_type == zipfile.ZIP_STORED, name + ' stores noise')
        check(z.getinfo('rows.db').compress_type == zipfile.ZIP_DEFLATED, name + ' deflates text')
        check(z.read('from/disk.txt') == open('zw-disk.txt', 'rb').read(), name + ' file from disk')

with zipfile.ZipFile('zw-many.zip') as z:
    names = z.namelist()
    check(len(names) == 70000, 'zw-many.zip has 70000 members, not %d' % len(names))
    check(z.read('m/69999') == str(69999 * 7).encode(), 'zw-many.zip last member')

big_text = open('zw-big-text.txt', 'rb').read()
big_noise = open('zw-big-noise.bin', 'rb').read()
for name in ('zw-stream.zip', 'zw-stream64.zip'):
    with zipfile.ZipFile(name) as z:
        check(z.testzip() is None, name + ' testzip')
        check(z.read('big/text.txt') == big_text, name + ' streamed text')
        check(z.read('big/forced.txt') == big_text, name + ' streamed forced deflate')
        check(z.read('big/noise.bin') == big_noise, name + ' streamed noise')
        check(z.getinfo('big/text.txt').compress_type == zipfile.ZIP_DEFLATED, name + ' deflates big text')
        check(z.getinfo('big/noise.bin').compress_type == zipfile.ZIP_STORED, name + ' stores big noise')
        check(z.read('after.txt') == b'after', name + ' member after')

print('second opinion:', 'ok' if not failed else '%d failed' % failed)
sys.exit(1 if failed else 0)
