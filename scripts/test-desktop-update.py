"""Exercise replacement in temporary folders. Never launch the user's app."""
import os, hashlib, subprocess, sys, tempfile
from pathlib import Path

src = Path(__file__).resolve().parents[1]/'crates/dotdir/src'
with tempfile.TemporaryDirectory(prefix='DotDir update ') as tmp:
    root = Path(tmp)
    target = root/'My DotDir'
    package = root/'new package'
    env = dict(os.environ, DD_PID='99999999', DD_PACKAGE=str(package), DD_TARGET=str(target))
    target.write_text('old')
    package.write_text('#!/bin/sh\necho launched > "$DD_TARGET.ok"\n')
    rejected = subprocess.run(['/bin/sh',src/'update-linux.sh'],env=dict(env,DD_SHA256='invalid'))
    assert rejected.returncode != 0 and target.read_text() == 'old'
    env['DD_SHA256']=hashlib.sha256(package.read_bytes()).hexdigest()
    subprocess.run(['/bin/sh',src/'update-linux.sh'],env=env,check=True)
    assert Path(str(target)+'.ok').exists()
    assert next(root.glob('.dotdir-update.*/previous')).read_text()=='old'
    if sys.platform=='darwin' and len(sys.argv)==3:
        dmg,version=sys.argv[1:]
        target=root/'My DotDir.app'
        target.mkdir()
        (target/'original').touch()
        env.update(DD_SHA256=hashlib.sha256(Path(dmg).read_bytes()).hexdigest(),DD_PACKAGE=str(Path(dmg).resolve()),DD_VERSION=version,DD_TARGET=str(target))
        script=(src/'update-macos.sh').read_text()
        for wanted,launch,success in [('0.0.0','true',False),(version,'false',False),(version,'true',True)]:
            result=subprocess.run(['/bin/sh','-c',script.replace('open "$DD_TARGET"',launch)],env=dict(env,DD_VERSION=wanted))
            assert (result.returncode==0)==success
            assert (target/'original').exists()!=success
        assert (target/'Contents/MacOS/dotdir').exists()
