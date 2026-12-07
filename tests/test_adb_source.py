import hashlib, os, subprocess, tempfile, unittest
from pathlib import Path
from types import SimpleNamespace

from copyfiles_app.adb_source import (AdbClient, AdbError, AndroidImporter,
                                      es_ruta_excluida, parse_devices, parse_stat_lines)


class FakePhone:
    """Simula adb: devices, shell find/stat/sha256sum/rm, pull."""
    def __init__(self, files, fail_pull_times=0):
        self.files = files  # path -> (bytes, mtime)
        self.fail = fail_pull_times
        self.calls = []

    def __call__(self, cmd, **kw):
        args = cmd[1:]
        if args[:2] == ["-s", "SER"]:
            args = args[2:]
        self.calls.append(args)
        ok = lambda out="": SimpleNamespace(returncode=0, stdout=out.encode(), stderr=b"")
        if args[0] == "devices":
            return ok("List of devices attached\nSER device usb:1 model:Pixel_8 transport_id:1\n")
        if args[0] == "shell" and args[1].startswith("find"):
            return ok("".join(f"{len(d)}|{m}|{p}\n" for p, (d, m) in self.files.items()))
        if args[0] == "shell" and args[1].startswith("sha256sum"):
            p = args[1].split(" ", 1)[1].strip("'")
            return ok(hashlib.sha256(self.files[p][0]).hexdigest() + "  " + p + "\n")
        if args[0] == "shell" and args[1].startswith("rm -f"):
            self.files.pop(args[1].split(" ", 2)[2].strip("'"), None)
            return ok()
        if args[0] == "pull":
            if self.fail > 0:
                self.fail -= 1
                return SimpleNamespace(returncode=1, stdout=b"", stderr=b"error: closed")
            Path(args[3]).write_bytes(self.files[args[2]][0])
            return ok("1 file pulled")
        raise AssertionError(args)


class T(unittest.TestCase):
    def mk(self, phone, tmp, **kw):
        c = AdbClient("adb", runner=phone)
        logs = []
        imp = AndroidImporter(c, "SER", ["/sdcard"], Path(tmp) / "st", lambda m, n="": logs.append(m),
                              lambda n: None, checkpoint_path=Path(tmp) / "ck.json", pausa_reintento=0, **kw)
        return imp, logs

    def test_parse(self):
        d = parse_devices("List of devices attached\nSER device usb:1 model:Pixel_8\nX unauthorized\n")
        self.assertEqual([x.state for x in d], ["device", "unauthorized"])
        self.assertEqual(d[0].model, "Pixel 8")
        r = parse_stat_lines("12|1700000000|/sdcard/DCIM/a|b.jpg\nbasura\n")
        self.assertEqual(r[0].path, "/sdcard/DCIM/a|b.jpg")

    def test_exclusiones(self):
        self.assertTrue(es_ruta_excluida("/sdcard/Android/data/x/y"))
        self.assertTrue(es_ruta_excluida("/sdcard/DCIM/.thumbnails/1"))
        self.assertTrue(es_ruta_excluida("/sdcard/DCIM/.trashed-123-a.jpg"))
        self.assertFalse(es_ruta_excluida("/sdcard/DCIM/Camera/a.jpg"))

    def test_copia_verifica_y_reanuda(self):
        with tempfile.TemporaryDirectory() as tmp:
            phone = FakePhone({"/sdcard/DCIM/Camera/a.jpg": (b"AAA", 1700000000),
                               "/sdcard/WhatsApp/Media/b.mp4": (b"BBBB", 1700000100)})
            imp, _ = self.mk(phone, tmp)
            r = imp.iniciar()
            self.assertEqual((r["copiados"], r["errores"], r["borrados"]), (2, 0, 0))
            f = Path(tmp) / "st/DCIM/Camera/a.jpg"
            self.assertEqual(f.read_bytes(), b"AAA")
            self.assertEqual(int(f.stat().st_mtime), 1700000000)
            self.assertEqual(len(phone.files), 2)  # nada borrado
            imp2, _ = self.mk(phone, tmp)
            r2 = imp2.iniciar()
            self.assertEqual((r2["copiados"], r2["saltados"]), (0, 2))

    def test_reintento_tras_fallo(self):
        with tempfile.TemporaryDirectory() as tmp:
            phone = FakePhone({"/sdcard/DCIM/a.jpg": (b"AAA", 1)}, fail_pull_times=2)
            imp, _ = self.mk(phone, tmp, hilos=1)
            self.assertEqual(imp.iniciar()["copiados"], 1)

    def test_fallo_definitivo_no_borra(self):
        with tempfile.TemporaryDirectory() as tmp:
            phone = FakePhone({"/sdcard/DCIM/a.jpg": (b"AAA", 1)}, fail_pull_times=99)
            imp, _ = self.mk(phone, tmp, hilos=1, borrar_tras_verificar=True)
            r = imp.iniciar()
            self.assertEqual((r["errores"], r["borrados"]), (1, 0))
            self.assertEqual(len(phone.files), 1)

    def test_borrado_solo_si_verificado(self):
        with tempfile.TemporaryDirectory() as tmp:
            phone = FakePhone({"/sdcard/DCIM/a.jpg": (b"AAA", 1)})
            imp, _ = self.mk(phone, tmp, borrar_tras_verificar=True)
            r = imp.iniciar()
            self.assertEqual((r["copiados"], r["borrados"]), (1, 1))
            self.assertEqual(phone.files, {})
            self.assertTrue((Path(tmp) / "st/DCIM/a.jpg").exists())


class SyncSeq(unittest.TestCase):
    def test_contador_cacheado_y_move_verificado(self):
        from copyfiles_app.models import AppConfig
        from copyfiles_app.sync_engine import SyncEngine
        with tempfile.TemporaryDirectory() as tmp:
            o, d = Path(tmp) / "o", Path(tmp) / "d"
            o.mkdir(); d.mkdir()
            for i in range(5):
                (o / f"f{i}.jpg").write_bytes(b"x%d" % i)
            cfg = AppConfig(origen=str(o), destino=str(d), patron_renombrado="FOTO_{secuencial}",
                            modo_mover=True)
            hist = SimpleNamespace(append=lambda *a, **k: None)
            e = SyncEngine(cfg, lambda m, n="": None, lambda n: None, history=hist,
                           checkpoint_path=Path(tmp) / "ck.json")
            e.activo = True
            e.iniciar()
            nombres = sorted(p.name for p in d.iterdir())
            self.assertEqual(len(nombres), 5)
            self.assertEqual(len(set(nombres)), 5)
            self.assertEqual(list(o.iterdir()), [])


if __name__ == "__main__":
    unittest.main()
