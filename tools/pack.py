"""pack.py DIR OUT: a zip for Windows, a tar.gz with executable programs elsewhere."""
import os
import sys
import tarfile
import zipfile

src, out = sys.argv[1], sys.argv[2]
name = os.path.basename(src)
files = [os.path.join(d, f) for d, _, fs in os.walk(src) for f in fs]
inside = lambda p: name + "/" + os.path.relpath(p, src).replace("\\", "/")
if "windows" in name:
    with zipfile.ZipFile(f"{out}/{name}.zip", "w", zipfile.ZIP_DEFLATED) as z:
        for p in files:
            z.write(p, inside(p))
else:

    def mode(t):
        program = os.path.basename(t.name) in ("rustbox-agent", "rustbox-hook")
        t.mode, t.uid, t.gid, t.uname, t.gname = (0o755 if program else 0o644), 0, 0, "", ""
        return t

    with tarfile.open(f"{out}/{name}.tar.gz", "w:gz") as z:
        for p in files:
            z.add(p, inside(p), filter=mode)
