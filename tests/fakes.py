"""Móviles simulados para pruebas (varios dispositivos, pull y push)."""
import hashlib
import shlex
from pathlib import Path
from types import SimpleNamespace


class FakeAdb:
    """Callable que sustituye a subprocess.run: ``AdbClient('adb', runner=FakeAdb({...}))``.
    ``moviles``: {serial: {ruta_remota: (bytes, mtime)}}."""

    def __init__(self, moviles):
        self.m = moviles
        self.log = []

    def __call__(self, cmd, **kw):
        args = cmd[1:]
        serial = None
        if args[:1] == ["-s"]:
            serial, args = args[1], args[2:]
        self.log.append((serial, args))
        ok = lambda out="": SimpleNamespace(returncode=0, stdout=out.encode(), stderr=b"")
        fallo = lambda err: SimpleNamespace(returncode=1, stdout=b"", stderr=err.encode())
        if args[0] == "devices":
            return ok("List of devices attached\n" + "".join(f"{s} device model:Fake_{s}\n" for s in self.m))
        fs = self.m[serial]
        if args[0] == "shell":
            partes = shlex.split(args[1])
            if partes[0] == "find":
                raiz = partes[1].rstrip("/")
                sel = [(p, d, t) for p, (d, t) in fs.items() if p == raiz or p.startswith(raiz + "/")]
                return ok("".join(f"{len(d)}|{t}|{p}\n" for p, d, t in sel))
            if partes[0] == "sha256sum":
                p = partes[1]
                if p not in fs:
                    return fallo("No such file")
                return ok(hashlib.sha256(fs[p][0]).hexdigest() + "  " + p + "\n")
            if partes[0] == "rm":
                fs.pop(partes[-1], None)
                return ok()
            if partes[0] == "mkdir":
                return ok()
            if partes[0] == "mv":
                if partes[1] not in fs:
                    return fallo("No such file")
                fs[partes[2]] = fs.pop(partes[1])
                return ok()
            raise AssertionError(partes)
        if args[0] == "pull":
            if args[2] not in fs:
                return fallo("remote object does not exist")
            Path(args[3]).write_bytes(fs[args[2]][0])
            return ok("1 file pulled")
        if args[0] == "push":
            fs[args[3]] = (Path(args[2]).read_bytes(), 0)
            return ok("1 file pushed")
        raise AssertionError(args)
