"""One function of a Windows exe, disassembled, its calls by name.

  python tools/size/dis.py <exe> <file.map> <end of the demangled name> > out.s
"""
import os
import re
import subprocess
import sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import shapes
exe, mp, suf = sys.argv[1:4]
O = os.path.join(shapes.BIN, 'llvm-objdump.exe')
fs=shapes.map_functions(mp)
for a,s,n in fs:
    if n.endswith(suf):
        b=0x140001000+a
        out=subprocess.run([O,'-d','--no-show-raw-insn',f'--start-address={b}',f'--stop-address={b+s}',exe],capture_output=True,text=True).stdout
        names={0x140001000+x:z for x,_,z in fs}
        out=re.sub(r'callq\t0x([0-9a-f]+) <[^>]*>',lambda m:'callq\t'+names.get(int(m[1],16),m[1])[-60:],out)
        print(f'; {n}: {s} bytes'); print(out); break
