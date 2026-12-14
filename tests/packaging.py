"""No Git commands or real repositories. Check opt-out and passive discovery."""
from organize import Path, launch, tempfile, binary
import subprocess, struct

with tempfile.TemporaryDirectory() as tmp:
    home = Path(tmp)
    root = home / 'demo'
    root.mkdir()
    (root / 'notes').write_text('private')
    with launch(home, 160) as wait:
        wait(checkpoint='off')
        wait(b'hello\r', last='completed', checkpoint='off')
        wait(b'\x1b', mode='Normal')
    assert list(root.iterdir()) == [root / 'notes']
    assert (root / 'notes').read_text() == 'private'
    print('PASS default fake turn leaves non-repository untouched')

    fake = home / '.local/bin/claude'
    fake.parent.mkdir(parents=True)
    missing = b'/missing/koyori-loader\0'
    header = bytearray(120)
    header[:6] = b'\x7fELF\x02\x01'
    struct.pack_into('<Q', header, 32, 64)
    struct.pack_into('<HH', header, 54, 56, 1)
    struct.pack_into('<IIQ', header, 64, 3, 0, len(header))
    struct.pack_into('<Q', header, 96, len(missing))
    for data in (header + missing, b'#!/missing/koyori-loader\n'):
        fake.write_bytes(data)
        fake.chmod(0o700)
        report = subprocess.check_output([binary, 'doctor'], cwd=root, env={'HOME':tmp}, timeout=3)
        assert b'missing loader' in report and b'nix-ld' in report, report
    print('PASS passive missing ELF and script loader diagnostics')
