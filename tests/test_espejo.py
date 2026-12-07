import os, tempfile, unittest
from pathlib import Path

from copyfiles_app.mirror_engine import CUARENTENA, MirrorEngine


def w(p, data, mtime=None):
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_bytes(data)
    if mtime:
        os.utime(p, (mtime, mtime))


def tree(p):
    return sorted(x.relative_to(p).as_posix() for x in p.rglob("*") if x.is_file() and CUARENTENA not in x.parts)


def eng(t, **kw):
    return MirrorEngine(str(t / "o"), [str(t / "d1")] + ([str(t / "d2")] if kw.pop("dos", False) else []),
                        lambda m, n="": None, **kw)


class T(unittest.TestCase):
    def test_copia_nuevos_actualiza_y_es_idempotente(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            w(t / "o/a.txt", b"A", 1000); w(t / "o/s/b.txt", b"BB", 1000)
            e = eng(t)
            r = e.ejecutar()
            self.assertEqual((r["copiados"], r["errores"]), (2, 0))
            self.assertEqual(tree(t / "d1"), ["a.txt", "s/b.txt"])
            self.assertEqual(int((t / "d1/a.txt").stat().st_mtime), 1000)
            r2 = eng(t).ejecutar()
            self.assertEqual((r2["copiados"], r2["actualizados"], r2["iguales"]), (0, 0, 2))
            w(t / "o/a.txt", b"AAAA", 2000)
            r3 = eng(t).ejecutar()
            self.assertEqual(r3["actualizados"], 1)
            self.assertEqual((t / "d1/a.txt").read_bytes(), b"AAAA")

    def test_sobrantes_no_se_tocan_por_defecto(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            w(t / "o/a.txt", b"A"); w(t / "d1/viejo.txt", b"V")
            r = eng(t).ejecutar()
            self.assertEqual(r["borrados"], 0)
            self.assertTrue((t / "d1/viejo.txt").exists())

    def test_borrar_sobrantes_cuarentena_reversible(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            w(t / "o/a.txt", b"A"); w(t / "d1/sub/viejo.txt", b"V")
            r = eng(t, borrar_sobrantes=True).ejecutar()
            self.assertEqual(r["borrados"], 1)
            self.assertFalse((t / "d1/sub").exists())  # carpeta vacía limpiada
            q = list((t / "d1" / CUARENTENA).rglob("viejo.txt"))
            self.assertEqual(len(q), 1)
            self.assertEqual(q[0].read_bytes(), b"V")
            r2 = eng(t, borrar_sobrantes=True).ejecutar()  # la cuarentena no se vuelve a borrar
            self.assertEqual((r2["borrados"], r2["errores"]), (0, 0))

    def test_borrado_permanente(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            w(t / "o/a.txt", b"A"); w(t / "d1/viejo.txt", b"V")
            eng(t, borrar_sobrantes=True, modo_borrado="permanente").ejecutar()
            self.assertEqual(tree(t / "d1"), ["a.txt"])
            self.assertFalse((t / "d1" / CUARENTENA).exists())

    def test_origen_vacio_no_vacia_el_destino(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            (t / "o").mkdir(); w(t / "d1/importante.txt", b"I")
            r = eng(t, borrar_sobrantes=True).ejecutar()
            self.assertGreater(r["errores"], 0)
            self.assertTrue((t / "d1/importante.txt").exists())

    def test_origen_inexistente(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            w(t / "d1/importante.txt", b"I")
            r = eng(t, borrar_sobrantes=True).ejecutar()
            self.assertGreater(r["errores"], 0)
            self.assertTrue((t / "d1/importante.txt").exists())

    def test_simulacion_no_toca_nada(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            w(t / "o/a.txt", b"A"); w(t / "d1/viejo.txt", b"V")
            e = eng(t, borrar_sobrantes=True)
            plan = e.planificar()
            self.assertEqual((plan.cuenta("copiar"), plan.cuenta("borrar")), (1, 1))
            e.ejecutar(plan, dry_run=True)
            self.assertEqual(tree(t / "d1"), ["viejo.txt"])

    def test_dos_destinos(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            w(t / "o/a.txt", b"A"); w(t / "d2/otro.txt", b"O")
            r = eng(t, dos=True, borrar_sobrantes=True, modo_borrado="permanente").ejecutar()
            self.assertEqual(tree(t / "d1"), ["a.txt"])
            self.assertEqual(tree(t / "d2"), ["a.txt"])
            self.assertEqual(r["borrados"], 1)

    def test_comparar_por_contenido_detecta_mismo_tamano_y_fecha(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            w(t / "o/a.bin", b"AAAA", 5000); w(t / "d1/a.bin", b"AAAB", 5000)
            self.assertEqual(eng(t).planificar().cuenta("actualizar"), 0)  # tamaño+fecha: "igual"
            self.assertEqual(eng(t, comparar="contenido").planificar().cuenta("actualizar"), 1)

    def test_mascaras_no_copian_ni_borran(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            w(t / "o/a.jpg", b"A"); w(t / "o/b.tmp", b"T"); w(t / "d1/c.tmp", b"C")
            eng(t, borrar_sobrantes=True, modo_borrado="permanente", mascara_excluir="*.tmp").ejecutar()
            self.assertEqual(tree(t / "d1"), ["a.jpg", "c.tmp"])

    def test_destino_dentro_del_origen_o_raiz_rechazado(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            w(t / "o/a.txt", b"A")
            e = MirrorEngine(str(t / "o"), [str(t / "o/copia")], lambda m, n="": None)
            self.assertIsNotNone(e.validar())
            e = MirrorEngine(str(t / "o"), [str(t)], lambda m, n="": None)
            self.assertIsNotNone(e.validar())  # contiene al origen
            e = MirrorEngine(str(t / "o"), ["/"], lambda m, n="": None)
            self.assertIsNotNone(e.validar())

    def test_fallo_de_copia_no_borra_sobrantes_y_no_deja_part(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            w(t / "o/a.txt", b"A"); w(t / "d1/viejo.txt", b"V")
            e = eng(t, borrar_sobrantes=True, modo_borrado="permanente")
            with mock.patch("copyfiles_app.mirror_engine.shutil.copy2", side_effect=OSError("disco lleno")):
                r = e.ejecutar()
            self.assertGreater(r["errores"], 0)
            self.assertEqual(len(list((t / "d1").rglob("*.part"))), 0)
            self.assertTrue((t / "d1/viejo.txt").exists())  # sin borrados si hubo errores
            self.assertTrue((t / "o/a.txt").exists())


if __name__ == "__main__":
    unittest.main()
