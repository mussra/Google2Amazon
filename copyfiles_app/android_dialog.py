"""Ventana "Importar desde Android (ADB)". Solo presentación; la lógica
está en adb_source.AndroidImporter."""
from __future__ import annotations

import threading
from pathlib import Path
from tkinter import messagebox

import customtkinter as ctk

from .adb_source import AdbClient, AdbError, AndroidImporter, carpeta_staging, staging_raiz_para
from .constants import APP_HOME


class AndroidImportDialog(ctk.CTkToplevel):
    def __init__(self, app) -> None:
        super().__init__(app.root)
        self.app = app
        self.title("Importar desde Android (ADB)")
        self.geometry("720x640")
        self.client = AdbClient()
        self.importer: AndroidImporter | None = None
        self._devs: dict[str, str] = {}
        self._build()
        self.after(200, self._refrescar)

    def _build(self) -> None:
        cfg = self.app.config
        ctk.CTkLabel(self, text="1) En el móvil: Ajustes > Opciones de desarrollador > Depuración USB "
                                "(o Depuración inalámbrica). Conecta el cable y acepta el aviso.",
                     wraplength=680, justify="left").pack(padx=15, pady=(12, 6), anchor="w")

        f = ctk.CTkFrame(self)
        f.pack(fill="x", padx=15, pady=5)
        self.combo_dev = ctk.CTkComboBox(f, values=["(sin dispositivos)"], width=380)
        self.combo_dev.pack(side="left", padx=10, pady=8)
        ctk.CTkButton(f, text="🔄 Buscar", width=90, command=self._refrescar).pack(side="left", padx=5)

        fw = ctk.CTkFrame(self)
        fw.pack(fill="x", padx=15, pady=5)
        ctk.CTkLabel(fw, text="WiFi (opcional):").grid(row=0, column=0, padx=8, pady=4, sticky="w")
        self.txt_pair = ctk.CTkEntry(fw, width=170, placeholder_text="IP:puerto emparejar")
        self.txt_pair.grid(row=0, column=1, padx=4)
        self.txt_code = ctk.CTkEntry(fw, width=90, placeholder_text="código")
        self.txt_code.grid(row=0, column=2, padx=4)
        ctk.CTkButton(fw, text="Emparejar", width=90, command=self._emparejar).grid(row=0, column=3, padx=4)
        self.txt_conn = ctk.CTkEntry(fw, width=170, placeholder_text="IP:puerto conectar")
        self.txt_conn.grid(row=1, column=1, padx=4, pady=4)
        ctk.CTkButton(fw, text="Conectar", width=90, command=self._conectar).grid(row=1, column=3, padx=4)

        ctk.CTkLabel(self, text="2) Carpetas del móvil (una por línea). /sdcard = todo el almacenamiento:"
                     ).pack(padx=15, pady=(8, 2), anchor="w")
        self.txt_roots = ctk.CTkTextbox(self, height=70)
        self.txt_roots.pack(fill="x", padx=15)
        self.txt_roots.insert("1.0", cfg.android_roots)

        fo = ctk.CTkFrame(self)
        fo.pack(fill="x", padx=15, pady=8)
        ctk.CTkLabel(fo, text="Copias a la vez:").pack(side="left", padx=8)
        self.combo_hilos = ctk.CTkComboBox(fo, values=["1", "2", "3", "4", "6", "8"], width=70)
        self.combo_hilos.set(str(cfg.android_hilos))
        self.combo_hilos.pack(side="left")
        self.var_hash = ctk.BooleanVar(value=cfg.android_verificar_hash)
        ctk.CTkCheckBox(fo, text="Verificar SHA-256 (más lento, más seguro)",
                        variable=self.var_hash).pack(side="left", padx=15)

        self.var_borrar = ctk.BooleanVar(value=cfg.android_borrar_tras_verificar)
        ctk.CTkCheckBox(self, text="Borrar del móvil cada fichero SOLO después de verificarlo "
                                   "(desactivado por defecto)", variable=self.var_borrar,
                        text_color="#ef9a9a").pack(padx=15, pady=4, anchor="w")

        self.lbl_info = ctk.CTkLabel(self, text="", wraplength=680, justify="left")
        self.lbl_info.pack(padx=15, pady=4, anchor="w")
        self.btn_go = ctk.CTkButton(self, text="⬇️ Importar", command=self._lanzar,
                                    fg_color="#1b5e20", hover_color="#2e7d32")
        self.btn_go.pack(pady=6)
        self.txt_log = ctk.CTkTextbox(self, height=170, state="disabled")
        self.txt_log.pack(fill="both", expand=True, padx=15, pady=(0, 12))

    # ---- utilidades ----------------------------------------------------
    def _log(self, msg: str, nivel: str = "info") -> None:
        def _do():
            self.txt_log.configure(state="normal")
            self.txt_log.insert("end", msg + "\n")
            self.txt_log.see("end")
            self.txt_log.configure(state="disabled")
        self.after(0, _do)

    def _info(self, msg: str) -> None:
        self.after(0, lambda: self.lbl_info.configure(text=msg))

    def _hilo(self, fn) -> None:
        def run():
            try:
                fn()
            except AdbError as exc:
                self._log(f"❌ {exc}", "error")
        threading.Thread(target=run, daemon=True).start()

    def _refrescar(self) -> None:
        def work():
            if not self.client.disponible:
                self._info("No se encontró adb (carpeta platform-tools junto a la app).")
                return
            self.client.start_server()
            devs = self.client.devices()
            self._devs = {d.label(): d.serial for d in devs if d.ready}
            nombres = list(self._devs) or ["(sin dispositivos)"]

            def _ui():
                self.combo_dev.configure(values=nombres)
                self.combo_dev.set(nombres[0])
            self.after(0, _ui)
            raros = [d for d in devs if not d.ready]
            self._info(f"{len(self._devs)} dispositivo(s) listos." +
                       (" Hay uno 'unauthorized': mira el aviso en el móvil y acepta." if raros else ""))
        self._hilo(work)

    def _emparejar(self) -> None:
        hp, code = self.txt_pair.get().strip(), self.txt_code.get().strip()
        self._hilo(lambda: self._log("🔗 " + self.client.pair(hp, code)))

    def _conectar(self) -> None:
        hp = self.txt_conn.get().strip()

        def work():
            self._log("📶 " + self.client.connect(hp))
            self._refrescar()
        self._hilo(work)

    # ---- importación ---------------------------------------------------
    def _lanzar(self) -> None:
        if self.importer and self.importer.activo:
            self.importer.detener()
            self._log("⏹️ Deteniendo... (se puede reanudar después)")
            return
        serial = self._devs.get(self.combo_dev.get())
        if not serial:
            messagebox.showwarning("Android", "No hay ningún móvil listo. Pulsa Buscar.", parent=self)
            return
        destino = self.app.txt_destino.get().strip()
        if not destino:
            messagebox.showwarning("Android", "Define primero la carpeta destino en la pestaña principal.",
                                   parent=self)
            return
        roots = [r.strip() for r in self.txt_roots.get("1.0", "end").splitlines() if r.strip()]
        if self.var_borrar.get() and not messagebox.askyesno(
                "Borrar del móvil",
                "Se borrará del móvil cada fichero tras copiarlo y verificar su SHA-256. ¿Seguro?",
                parent=self):
            return
        try:
            hilos = int(self.combo_hilos.get())
        except ValueError:
            hilos = 3
        cfg = self.app.config
        cfg.android_roots = "\n".join(roots) or "/sdcard"
        cfg.android_hilos = hilos
        cfg.android_verificar_hash = self.var_hash.get()
        cfg.android_borrar_tras_verificar = self.var_borrar.get()
        cfg.save()

        try:
            staging_raiz = staging_raiz_para(destino)
        except AdbError as exc:
            messagebox.showwarning("Android", str(exc), parent=self)
            return
        staging = carpeta_staging(staging_raiz, serial)  # una subcarpeta por móvil
        ck = APP_HOME / f"CopyFiles_checkpoint_android_{staging.name}.json"
        self.importer = AndroidImporter(
            self.client, serial, roots, staging, self._log, lambda n: None,
            hilos=hilos, verificar_hash=self.var_hash.get(),
            borrar_tras_verificar=self.var_borrar.get(), checkpoint_path=ck)
        self.btn_go.configure(text="🛑 Detener", fg_color="#b71c1c", hover_color="#c62828")

        def work():
            try:
                r = self.importer.iniciar()
            finally:
                self.after(0, lambda: self.btn_go.configure(
                    text="⬇️ Importar", fg_color="#1b5e20", hover_color="#2e7d32"))
            self._log(f"Fin: {r['copiados']} copiados, {r['saltados']} ya estaban, "
                      f"{r['errores']} errores, {r['borrados']} borrados del móvil.")
            if r["errores"] == 0 and r["copiados"] + r["saltados"] > 0:
                def _fin():
                    self.app.txt_origen.delete(0, "end")
                    self.app.txt_origen.insert(0, str(staging_raiz))
                    self.app._guardar_config_live()
                    self._info("Listo. El origen de la pestaña principal apunta ya a la carpeta "
                               "importada: pulsa Lanzar allí para organizar (renombrar/duplicados).")
                self.after(0, _fin)
        threading.Thread(target=work, daemon=True).start()
