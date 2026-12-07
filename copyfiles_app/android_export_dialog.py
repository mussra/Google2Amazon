"""Ventana "Exportar al móvil (ADB)": envía una carpeta del PC al móvil.
Solo presentación; la lógica está en adb_source.AndroidExporter (no pisa nada,
verifica cada fichero)."""
from __future__ import annotations

import threading
from tkinter import filedialog, messagebox

import customtkinter as ctk

from .adb_source import AdbClient, AdbError, AndroidExporter


class AndroidExportDialog(ctk.CTkToplevel):
    def __init__(self, app) -> None:
        super().__init__(app.root)
        self.app = app
        self.title("Exportar al móvil (ADB)")
        self.geometry("680x520")
        self.client = AdbClient()
        self.exporter: AndroidExporter | None = None
        self._devs: dict[str, str] = {}
        self._build()
        self.after(200, self._refrescar)

    def _build(self) -> None:
        ctk.CTkLabel(self, text="Envía una carpeta del PC al móvil. Nunca pisa nada: lo que ya está igual "
                                "se salta, lo distinto se sube con otro nombre, y cada fichero se verifica.",
                     wraplength=640, justify="left").pack(padx=15, pady=(12, 6), anchor="w")
        f = ctk.CTkFrame(self)
        f.pack(fill="x", padx=15, pady=5)
        self.combo_dev = ctk.CTkComboBox(f, values=["(sin dispositivos)"], width=380)
        self.combo_dev.pack(side="left", padx=10, pady=8)
        ctk.CTkButton(f, text="🔄 Buscar", width=90, command=self._refrescar).pack(side="left", padx=5)

        fl = ctk.CTkFrame(self)
        fl.pack(fill="x", padx=15, pady=5)
        ctk.CTkLabel(fl, text="Carpeta del PC:").grid(row=0, column=0, padx=8, pady=4, sticky="w")
        self.txt_local = ctk.CTkEntry(fl, width=380)
        self.txt_local.grid(row=0, column=1, padx=4)
        self.txt_local.insert(0, self.app.txt_destino.get().strip())
        ctk.CTkButton(fl, text="Examinar", width=90, command=self._examinar).grid(row=0, column=2, padx=4)
        ctk.CTkLabel(fl, text="Carpeta del móvil:").grid(row=1, column=0, padx=8, pady=4, sticky="w")
        self.txt_remoto = ctk.CTkEntry(fl, width=380)
        self.txt_remoto.grid(row=1, column=1, padx=4)
        self.txt_remoto.insert(0, "/sdcard/Organizado")

        self.var_hash = ctk.BooleanVar(value=True)
        ctk.CTkCheckBox(self, text="Verificar SHA-256 (más lento, más seguro)",
                        variable=self.var_hash).pack(padx=15, pady=6, anchor="w")
        self.btn_go = ctk.CTkButton(self, text="⬆️ Exportar", command=self._lanzar,
                                    fg_color="#1b5e20", hover_color="#2e7d32")
        self.btn_go.pack(pady=6)
        self.lbl_info = ctk.CTkLabel(self, text="", wraplength=640, justify="left")
        self.lbl_info.pack(padx=15, pady=2, anchor="w")
        self.txt_log = ctk.CTkTextbox(self, height=170, state="disabled")
        self.txt_log.pack(fill="both", expand=True, padx=15, pady=(0, 12))

    def _log(self, msg: str, nivel: str = "info") -> None:
        def _do():
            self.txt_log.configure(state="normal")
            self.txt_log.insert("end", msg + "\n")
            self.txt_log.see("end")
            self.txt_log.configure(state="disabled")
        self.after(0, _do)

    def _info(self, msg: str) -> None:
        self.after(0, lambda: self.lbl_info.configure(text=msg))

    def _examinar(self) -> None:
        d = filedialog.askdirectory(parent=self)
        if d:
            self.txt_local.delete(0, "end")
            self.txt_local.insert(0, d)

    def _refrescar(self) -> None:
        def work():
            try:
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
                self._info(f"{len(self._devs)} dispositivo(s) listos. "
                           "Para WiFi, conéctalo antes desde 'Importar desde Android'.")
            except AdbError as exc:
                self._log(f"❌ {exc}", "error")
        threading.Thread(target=work, daemon=True).start()

    def _lanzar(self) -> None:
        if self.exporter and self.exporter.activo:
            self.exporter.detener()
            self._log("⏹️ Deteniendo...")
            return
        serial = self._devs.get(self.combo_dev.get())
        if not serial:
            messagebox.showwarning("Android", "No hay ningún móvil listo. Pulsa Buscar.", parent=self)
            return
        local = self.txt_local.get().strip()
        remoto = self.txt_remoto.get().strip()
        if not local or not remoto.startswith("/"):
            messagebox.showwarning("Android", "Indica la carpeta del PC y una carpeta del móvil "
                                              "que empiece por / (ej. /sdcard/Organizado).", parent=self)
            return
        from pathlib import Path
        if not Path(local).is_dir():
            messagebox.showwarning("Android", "La carpeta del PC no existe.", parent=self)
            return
        self.exporter = AndroidExporter(self.client, serial, Path(local), remoto, self._log,
                                        verificar_hash=self.var_hash.get())
        self.btn_go.configure(text="🛑 Detener", fg_color="#b71c1c", hover_color="#c62828")

        def work():
            try:
                r = self.exporter.iniciar()
            finally:
                self.after(0, lambda: self.btn_go.configure(
                    text="⬆️ Exportar", fg_color="#1b5e20", hover_color="#2e7d32"))
            self._log(f"Fin: {r['enviados']} enviados, {r['iguales']} ya estaban, "
                      f"{r['renombrados']} con otro nombre, {r['errores']} errores.")
        threading.Thread(target=work, daemon=True).start()
