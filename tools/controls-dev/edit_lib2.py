# Exact-text replacement that keeps a file's line endings (controls audit
# 2027-01-01): edit(path, [(old, new), ...]) -- each old must be there once.
def edit(p, pairs, count=1):
    s = open(p, encoding='utf-8', newline='').read()
    crlf = '\r\n' in s
    for old, new in pairs:
        if crlf:
            old = old.replace('\n', '\r\n')
            new = new.replace('\n', '\r\n')
        assert s.count(old) == count, (p, s.count(old), old[:70])
        s = s.replace(old, new)
    open(p, 'w', encoding='utf-8', newline='').write(s)
