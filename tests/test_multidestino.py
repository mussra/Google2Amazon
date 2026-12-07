import tempfile, unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

from copyfiles_app.models import AppConfig
from copyfiles_app.sync_engine import SyncEngine

HIST = SimpleNamespace(append=lambda *a, **k: None)


def run(tmp, files, **cfgkw):
    t = Path(tmp)
    o = t / "o"; o.mkdir(exist_ok=True)
    for n, d in files.items():
        (o / n).parent.mkdir(parents=True, exist_ok=True)
        (o / n).write_bytes(d)
    cfg = AppConfig(origen=str(o), destino=str(t / "d1"), patron_renombrado="{nombre_origen}", **cfgkw)
    logs = []
    e = SyncEngine(cfg, lambda m, n="": logs.append((n, m)), lambda n: None, history=HIST,
                   checkpoint_path=t / "ck.json")
    e.activo = True
    e.iniciar()
    return t, o, e, logs


def tree(p):
    return sorted(str(x.relative_to(p)) for x in p.rglob("*") if x.is_file())


class T(unittest.TestCase):
    def test_copia_a_tres_destinos(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            t, o, e, logs = run(tmp, {"a.jpg": b"A", "s/b.jpg": b"BB"},
                                destinos_extra=f"{t/'d2'}\n{t/'d3'}", verificar_copia="hash")
            for d in ("d1", "d2", "d3"):
                self.assertEqual(tree(t / d), ["a.jpg", "b.jpg"], d)
            self.assertEqual(len(tree(o)), 2)  # copiar: origen intacto

    def test_mover_borra_origen_solo_si_todos_ok(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            t, o, e, _ = run(tmp, {"a.jpg": b"A"}, destinos_extra=str(t / "d2"), modo_mover=True)
            self.assertEqual(tree(o), [])
            self.assertEqual(tree(t / "d1"), ["a.jpg"])
            self.assertEqual(tree(t / "d2"), ["a.jpg"])

    def test_fallo_en_destino_extra_no_borra_origen_ni_marca_checkpoint(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            d2 = t / "d2"
            real = SyncEngine._copiar_con_seguridad

            def falla_en_d2(self, a, b):
                if str(d2) in str(b):
                    raise OSError("disco lleno")
                return real(self, a, b)
            with mock.patch.object(SyncEngine, "_copiar_con_seguridad", falla_en_d2):
                t, o, e, logs = run(tmp, {"a.jpg": b"A"}, destinos_extra=str(d2), modo_mover=True)
            self.assertEqual(tree(o), ["a.jpg"])
            self.assertTrue(any(n == "error" for n, _ in logs))
            self.assertEqual(e._completados, set())
            self.assertEqual(tree(d2), [])  # sin restos

    def test_copia_corrupta_en_extra_detectada(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            d2 = t / "d2"
            real = SyncEngine._copiar_con_seguridad

            def corrompe(self, a, b):
                real(self, a, b)
                if str(d2) in str(b):
                    Path(b).write_bytes(b"X")
            with mock.patch.object(SyncEngine, "_copiar_con_seguridad", corrompe):
                t, o, e, logs = run(tmp, {"a.jpg": b"A"}, destinos_extra=str(d2),
                                    modo_mover=True, verificar_copia="hash")
            self.assertEqual(tree(o), ["a.jpg"])
            self.assertEqual(tree(d2), [])

    def test_destino_dentro_del_origen_se_rechaza(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            t, o, e, logs = run(tmp, {"a.jpg": b"A"}, destinos_extra=str(t / "o" / "copia"))
            self.assertEqual(tree(t / "d1"), [])
            self.assertTrue(any("no puede" in m for _, m in logs))

    def test_destinos_repetidos_se_rechazan(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            t, o, e, logs = run(tmp, {"a.jpg": b"A"}, destinos_extra=str(t / "d1"))
            self.assertEqual(tree(t / "d1"), [])

    def test_mascaras_en_copia(self):
        with tempfile.TemporaryDirectory() as tmp:
            t, o, e, _ = run(tmp, {"a.jpg": b"A", "b.png": b"B", "c_thumb.jpg": b"C"},
                             mascara_incluir="*.jpg;*.png", mascara_excluir="*_thumb.*")
            self.assertEqual(tree(t / "d1"), ["a.jpg", "b.png"])

    def test_reintento_idempotente_con_destino_identico(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            t, o, e, _ = run(tmp, {"a.jpg": b"A"}, destinos_extra=str(t / "d2"))
            # nueva ejecución sin checkpoint: no debe duplicar en d2
            e2 = SyncEngine(e.cfg, lambda m, n="": None, lambda n: None, history=HIST,
                            checkpoint_path=t / "otro.json")
            e2.activo = True
            e2.iniciar()
            self.assertEqual(len(tree(t / "d2")), 1)

    def test_origen_vacio_y_unico_destino_sigue_funcionando(self):
        with tempfile.TemporaryDirectory() as tmp:
            t, o, e, _ = run(tmp, {"a.jpg": b"A"})
            self.assertEqual(tree(t / "d1"), ["a.jpg"])


if __name__ == "__main__":
    unittest.main()


class Secuencial(unittest.TestCase):
    def test_secuencial_correlativo_con_carpetas_por_fecha(self):
        import os
        with tempfile.TemporaryDirectory() as tmp:
            files = {f"f{i}.jpg": b"x%d" % i for i in range(5)}
            t = Path(tmp)
            o = t / "o"; o.mkdir()
            for n, d in files.items():
                (o / n).write_bytes(d)
                os.utime(o / n, (1700000000, 1700000000))  # misma fecha -> misma carpeta
            cfg = AppConfig(origen=str(o), destino=str(t / "d"), patron_renombrado="{año}/{mes}/FOTO_{secuencial}")
            e = SyncEngine(cfg, lambda m, n="": None, lambda n: None, history=HIST, checkpoint_path=t / "c.json")
            e.activo = True
            e.iniciar()
            self.assertEqual(sorted(p.name for p in (t / "d").rglob("*.jpg")),
                             [f"FOTO_000{i}.jpg" for i in range(1, 6)])
