# FuegoCraft Launcher

Tauri 2 (Rust + HTML/CSS/JS). Cliente único: Minecraft 26.3. Cuentas, roles y FuegoCraft+
conectados a tu backend en Cloudflare Workers + D1.

## Compilar en tu PC (Windows)
Necesitas Node.js 20+, Rust (rustup.rs) y las Build Tools de Visual Studio con C++.
```
npm install
npm run dev                          # modo desarrollo
npm run build -- --bundles nsis      # instalador para repartir
```

## Instalador sin instalar nada en tu PC
Sube esta carpeta a un repositorio de GitHub y ejecuta la acción "Compilar
FuegoCraft-Installer" (pestaña Actions → Run workflow). Al terminar, descarga
`FuegoCraft-Installer.exe` desde "Artifacts".

## Qué cambiar
- Backend: `src-tauri/src/cloud.rs` → `API_BASE`.
- Servidor de juego y enlaces: `src-tauri/src/main.rs` → `SERVER_HOST`, `LINKS`.
- Logo: `icon.png` (1024x1024) y `src/logo.webp`; `npm run icon` regenera los iconos.
