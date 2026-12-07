import json, os, tempfile, unittest
from pathlib import Path
from types import SimpleNamespace

from copyfiles_app.dup_rules import decidir_grupo, parsear_reglas
from copyfiles_app.duplicate_engine import DuplicateEngine, DuplicateOptions
from copyfiles_app.models import AppConfig
from copyfiles_app.persistence import HashCache
from copyfiles_app.sync_engine import SyncEngine

HIST = SimpleNamespace(append=lambda *a, **k: None)


class T(unittest.TestCase):
    def test_config_roundtrip_con_campos_nuevos(self):
        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp) / "c.json"
            c = AppConfig(destinos_extra="D:\\a\nE:\\b", dup_reglas="mas_antiguo", dup_modo_criba="completo",
                          espejo_borrar_sobrantes=True, mascara_excluir="*.tmp")
            c.save(p)
            c2 = AppConfig.load(p)
            self.assertEqual((c2.destinos_extra, c2.dup_reglas, c2.dup_modo_criba, c2.espejo_borrar_sobrantes),
                             (c.destinos_extra, "mas_antiguo", "completo", True))
            self.assertFalse(AppConfig().espejo_borrar_sobrantes)
            self.assertEqual(AppConfig().dup_modo_criba, "tamano")

    def test_flujo_completo_copia_doble_destino_y_limpieza_de_duplicados_con_reglas(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            o = t / "o"
            for n, d in {"Originales/a.jpg": b"AAA", "Descargas/a (1).jpg": b"AAA",
                         "Descargas/b.jpg": b"BBBB", "x.tmp": b"T"}.items():
                (o / n).parent.mkdir(parents=True, exist_ok=True)
                (o / n).write_bytes(d)
            cfg = AppConfig(origen=str(o), destino=str(t / "d1"), destinos_extra=str(t / "d2"),
                            patron_renombrado="{directorio}/{nombre_origen}", verificar_copia="hash",
                            mascara_excluir="*.tmp")
            e = SyncEngine(cfg, lambda m, n="": None, lambda n: None, history=HIST, checkpoint_path=t / "c.json")
            e.activo = True
            e.iniciar()
            for d in ("d1", "d2"):
                self.assertEqual(sorted(p.name for p in (t / d).rglob("*.*")), ["a (1).jpg", "a.jpg", "b.jpg"])
            dup = DuplicateEngine(hash_cache=HashCache(t / "h.db"), checkpoint_path=t / "dk.json")
            grupos, _ = dup.buscar_duplicados([str(t / "d1")], DuplicateOptions(), lambda x: None, lambda a, b: None)
            self.assertEqual(len(grupos), 1)
            reglas = parsear_reglas("preferir_ruta: Originales")
            for nodos in grupos.values():
                dec = decidir_grupo([n.path for n in nodos], reglas)
                for ruta, acc in dec.items():
                    if acc == "ELIMINAR":
                        self.assertGreater(dup.eliminar(ruta, "Eliminación Destructiva Permanente"), 0)
            self.assertEqual(sorted(p.name for p in (t / "d1").rglob("*.*")), ["a.jpg", "b.jpg"])
            self.assertTrue((t / "d1/Originales/a.jpg").exists())
            self.assertTrue((t / "d2/Descargas/a (1).jpg").exists())  # d2 no se toca


if __name__ == "__main__":
    unittest.main()
