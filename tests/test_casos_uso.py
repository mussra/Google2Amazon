"""Casos de uso extremo a extremo con un móvil simulado (sin dispositivo real)."""
import hashlib, tempfile, threading, unittest
from pathlib import Path
from types import SimpleNamespace

from copyfiles_app.adb_source import AdbClient, AdbError, AndroidImporter
from copyfiles_app.duplicate_engine import DuplicateEngine, DuplicateOptions
from copyfiles_app.models import AppConfig
from copyfiles_app.persistence import HashCache
from copyfiles_app.sync_engine import SyncEngine
from tests.test_adb_source import FakePhone

HIST = SimpleNamespace(append=lambda *a, **k: None)
NOLOG = lambda m, n="": None


def phone_completo(n=40):
    files = {}
    for i in range(n):
        files[f"/sdcard/DCIM/Camera/IMG_{i:04d}.jpg"] = (b"cam%d" % i * 10, 1700000000 + i * 86400)
    for i in range(10):
        files[f"/sdcard/Pictures/Screenshots/S_{i}.png"] = (b"shot%d" % i, 1700500000 + i)
    for i in range(10):
        files[f"/sdcard/WhatsApp/Media/WhatsApp Images/WA_{i}.jpg"] = (b"wa%d" % i, 1701000000 + i)
    files["/sdcard/Android/data/com.x/secreto.bin"] = (b"no", 1)
    files["/sdcard/DCIM/.thumbnails/t1"] = (b"t", 1)
    return files


class WifiYSetup(unittest.TestCase):
    def test_pair_connect(self):
        calls = []

        def runner(cmd, **kw):
            calls.append(cmd[1:])
            out = {"pair": "Successfully paired to 192.168.1.5:37000",
                   "connect": "connected to 192.168.1.5:40000"}[cmd[1]]
            return SimpleNamespace(returncode=0, stdout=out.encode(), stderr=b"")
        c = AdbClient("adb", runner=runner)
        self.assertIn("paired", c.pair("192.168.1.5:37000", "123456"))
        self.assertIn("connected", c.connect("192.168.1.5:40000"))
        self.assertEqual(calls[0], ["pair", "192.168.1.5:37000", "123456"])

    def test_connect_falla(self):
        def runner(cmd, **kw):
            return SimpleNamespace(returncode=0, stdout=b"failed to connect to 1.2.3.4:5555", stderr=b"")
        with self.assertRaises(AdbError):
            AdbClient("adb", runner=runner).connect("1.2.3.4:5555")

    def test_sin_adb(self):
        c = AdbClient.__new__(AdbClient)
        c.adb_path = None
        c._runner = None
        with self.assertRaises(AdbError):
            c.devices()

    def test_dispositivo_unauthorized_no_listo(self):
        def runner(cmd, **kw):
            return SimpleNamespace(returncode=0, stdout=b"List of devices attached\nSER unauthorized\n", stderr=b"")
        d = AdbClient("adb", runner=runner).devices()
        self.assertFalse(d[0].ready)


class ImportCompleto(unittest.TestCase):
    def test_todo_con_hash_excluye_basura_y_conserva_fechas(self):
        with tempfile.TemporaryDirectory() as tmp:
            ph = FakePhone(phone_completo())
            imp = AndroidImporter(AdbClient("adb", runner=ph), "SER", ["/sdcard"], Path(tmp) / "st",
                                  NOLOG, lambda n: None, hilos=4, verificar_hash=True,
                                  checkpoint_path=Path(tmp) / "ck.json")
            r = imp.iniciar()
            self.assertEqual((r["copiados"], r["errores"]), (60, 0))
            st = Path(tmp) / "st"
            self.assertFalse((st / "Android").exists())
            self.assertFalse((st / "DCIM/.thumbnails").exists())
            self.assertEqual(len(list(st.rglob("*.part"))), 0)
            for p, (data, m) in ph.files.items():
                if "Android/data" in p or ".thumbnails" in p:
                    continue
                loc = st / p.replace("/sdcard/", "")
                self.assertEqual(hashlib.sha256(loc.read_bytes()).hexdigest(), hashlib.sha256(data).hexdigest())
                self.assertEqual(int(loc.stat().st_mtime), m)
            self.assertEqual(len(ph.files), 62)  # nada borrado por defecto

    def test_reanudacion_tras_corte(self):
        with tempfile.TemporaryDirectory() as tmp:
            ph = FakePhone(phone_completo())
            n = {"v": 0}
            real = ph.__call__

            def cortando(cmd, **kw):
                if cmd[-3:-2] == ["pull"] or "pull" in cmd:
                    n["v"] += 1
                    if n["v"] > 20:
                        imp.detener()
                return real(cmd, **kw)
            imp = AndroidImporter(AdbClient("adb", runner=cortando), "SER", ["/sdcard"], Path(tmp) / "st",
                                  NOLOG, lambda n: None, hilos=1, checkpoint_path=Path(tmp) / "ck.json")
            r1 = imp.iniciar()
            self.assertTrue(0 < r1["copiados"] < 60)
            imp2 = AndroidImporter(AdbClient("adb", runner=ph), "SER", ["/sdcard"], Path(tmp) / "st",
                                   NOLOG, lambda n: None, hilos=2, checkpoint_path=Path(tmp) / "ck.json")
            r2 = imp2.iniciar()
            self.assertEqual(r1["copiados"] + r2["copiados"], 60)
            self.assertEqual(r2["saltados"], r1["copiados"])
            self.assertEqual(len([p for p in (Path(tmp) / "st").rglob("*") if p.is_file()]), 60)

    def test_corrupcion_detectada_por_hash_y_no_borra(self):
        with tempfile.TemporaryDirectory() as tmp:
            ph = FakePhone({"/sdcard/DCIM/a.jpg": (b"AAAA", 1)})
            real = ph.__call__

            def corrompe(cmd, **kw):
                res = real(cmd, **kw)
                if "pull" in cmd:  # mismo tamaño, contenido distinto
                    Path(cmd[-1]).write_bytes(b"AAAX")
                return res
            imp = AndroidImporter(AdbClient("adb", runner=corrompe), "SER", ["/sdcard"], Path(tmp) / "st",
                                  NOLOG, lambda n: None, hilos=1, borrar_tras_verificar=True,
                                  checkpoint_path=Path(tmp) / "ck.json", pausa_reintento=0)
            r = imp.iniciar()
            self.assertEqual((r["copiados"], r["errores"], r["borrados"]), (0, 1, 0))
            self.assertIn("/sdcard/DCIM/a.jpg", ph.files)
            self.assertFalse((Path(tmp) / "st/DCIM/a.jpg").exists())

    def test_tamano_distinto_sin_hash(self):
        with tempfile.TemporaryDirectory() as tmp:
            ph = FakePhone({"/sdcard/DCIM/a.jpg": (b"AAAA", 1)})
            real = ph.__call__

            def trunca(cmd, **kw):
                res = real(cmd, **kw)
                if "pull" in cmd:
                    Path(cmd[-1]).write_bytes(b"AA")
                return res
            imp = AndroidImporter(AdbClient("adb", runner=trunca), "SER", ["/sdcard"], Path(tmp) / "st",
                                  NOLOG, lambda n: None, hilos=1, verificar_hash=False,
                                  checkpoint_path=Path(tmp) / "ck.json", pausa_reintento=0)
            self.assertEqual(imp.iniciar()["errores"], 1)

    def test_movil_desconectado_para_tras_10_fallos(self):
        with tempfile.TemporaryDirectory() as tmp:
            ph = FakePhone(phone_completo(30), fail_pull_times=10**6)
            imp = AndroidImporter(AdbClient("adb", runner=ph), "SER", ["/sdcard"], Path(tmp) / "st",
                                  NOLOG, lambda n: None, hilos=1, reintentos=1, pausa_reintento=0,
                                  checkpoint_path=Path(tmp) / "ck.json")
            r = imp.iniciar()
            self.assertEqual(r["copiados"], 0)
            self.assertLess(r["errores"], 30)  # paró antes de intentarlo todo


class FlujoCompleto(unittest.TestCase):
    def test_android_a_organizado_con_duplicados(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            files = phone_completo(6)
            files["/sdcard/Pictures/copia_de_IMG_0000.jpg"] = files["/sdcard/DCIM/Camera/IMG_0000.jpg"]
            ph = FakePhone(files)
            st, dest = tmp / "d" / "_android_staging", tmp / "d"
            AndroidImporter(AdbClient("adb", runner=ph), "SER", ["/sdcard"], st, NOLOG, lambda n: None,
                            checkpoint_path=tmp / "ck.json").iniciar()
            cfg = AppConfig(origen=str(st), destino=str(dest / "org"), modo_mover=False,
                            patron_renombrado="{año}/{mes}/FOTO_{secuencial}")
            e = SyncEngine(cfg, NOLOG, lambda n: None, history=HIST, checkpoint_path=tmp / "s.json")
            e.activo = True
            e.iniciar()
            org = [p for p in (dest / "org").rglob("*.jpg")]
            self.assertEqual(len(org), 6 + 10 + 1)  # 6 cámara + 10 WA + 1 copia (Pictures) ; capturas son png
            self.assertEqual(len({p.name for p in org if p.parent == org[0].parent}), len([p for p in org if p.parent == org[0].parent]))
            dup = DuplicateEngine(hash_cache=HashCache(tmp / "h.db"), checkpoint_path=tmp / "dk.json")
            grupos, met = dup.buscar_duplicados([str(dest / "org")], DuplicateOptions(),
                                                lambda t: None, lambda a, b: None)
            self.assertTrue(any(len(v) >= 2 for v in grupos.values()))


class ClasicoYMover(unittest.TestCase):
    def _eng(self, tmp, **kw):
        o, d = tmp / "o", tmp / "d"
        o.mkdir(exist_ok=True); d.mkdir(exist_ok=True)
        cfg = AppConfig(origen=str(o), destino=str(d), patron_renombrado="IMG_{secuencial}", **kw)
        e = SyncEngine(cfg, NOLOG, lambda n: None, history=HIST, checkpoint_path=tmp / "s.json")
        e.activo = True
        return e, o, d

    def test_copiar_por_defecto_no_borra_y_sin_colisiones(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            e, o, d = self._eng(tmp)
            self.assertFalse(AppConfig().modo_mover)
            self.assertFalse(AppConfig().android_borrar_tras_verificar)
            for i in range(30):
                (o / f"f{i}.jpg").write_bytes(b"c%d" % i)
            e.iniciar()
            self.assertEqual(len(list(o.iterdir())), 30)
            self.assertEqual(len({p.name for p in d.iterdir()}), 30)

    def test_segunda_pasada_con_ficheros_previos_sigue_secuencia(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            e, o, d = self._eng(tmp)
            (o / "a.jpg").write_bytes(b"1"); e.iniciar()
            (o / "b.jpg").write_bytes(b"2")
            e2, _, _ = self._eng(tmp)
            e2.checkpoint_path = tmp / "otro.json"
            e2._completados.clear()
            e2.iniciar()
            nombres = sorted(p.name for p in d.iterdir())
            self.assertEqual(len(nombres), 3)  # a (1ª pasada) + a y b (2ª, sin checkpoint)
            self.assertEqual(len(set(nombres)), 3)  # ninguno pisa a otro

    def test_mover_borra_solo_si_identico(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            e, o, d = self._eng(tmp, modo_mover=True)
            (o / "a.jpg").write_bytes(b"AAA")
            e.iniciar()
            self.assertEqual(list(o.iterdir()), [])
            self.assertEqual(len(list(d.iterdir())), 1)

    def test_mover_no_borra_si_copia_corrupta(self):
        import shutil as sh
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            e, o, d = self._eng(tmp, modo_mover=True, copia_atomica=False)
            (o / "a.jpg").write_bytes(b"AAA")
            orig = sh.copy2

            def mala(s, t, *a, **k):
                orig(s, t, *a, **k)
                Path(t).write_bytes(b"AAX")
            import copyfiles_app.sync_engine as se
            se.shutil.copy2 = mala
            try:
                e.iniciar()
            finally:
                se.shutil.copy2 = orig
            self.assertTrue((o / "a.jpg").exists())

    def test_dry_run_no_toca_nada(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            e, o, d = self._eng(tmp, dry_run=True, modo_mover=True)
            (o / "a.jpg").write_bytes(b"AAA")
            e.iniciar()
            self.assertTrue((o / "a.jpg").exists())
            self.assertEqual(list(d.iterdir()), [])

    def test_config_antigua_sin_campos_android_carga(self):
        import json
        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp) / "c.json"
            p.write_text(json.dumps({"origen": "x", "destino": "y"}))
            c = AppConfig.load(p)
            self.assertEqual((c.android_roots, c.android_hilos, c.android_borrar_tras_verificar),
                             ("/sdcard", 3, False))


if __name__ == "__main__":
    unittest.main()
