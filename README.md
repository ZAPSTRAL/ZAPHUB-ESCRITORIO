# ZAPHUB para escritorio

La app de escritorio de [ZAPHUB](https://hub.zapstral.com): ventas, catálogo, CRM y avisos de pedidos de tu negocio, en su propia ventana.

**Descargala en [hub.zapstral.com/descargas](https://hub.zapstral.com/descargas).**

## Por qué Tauri y no Electron

| | Electron | **ZAPHUB (Tauri 2 + Rust)** |
|---|---|---|
| Instalador | ~100 MB | **~2 MB** |
| Motor web | un Chromium entero adentro de cada app | el que ya trae el sistema (WebView2, WebKitGTK) |
| Lo nativo | Node.js | **Rust** |

## Qué hace

- Ventana propia con barra de título a medida (atrás, adelante, recargar, inicio).
- Bandeja del sistema: cerrar la ventana no cierra la app.
- Arranca con la computadora, minimizada.
- Una sola instancia.
- Los enlaces externos se abren en tu navegador.
- Pantalla propia sin conexión, que reintenta sola.
- Actualizaciones automáticas firmadas (minisign).

## Seguridad

ZAPHUB (la web remota) **no tiene acceso a la API de Tauri**, salvo el permiso de redimensionar la ventana desde los bordes
(`src-tauri/capabilities/contenido.json`). Los botones de la ventana los maneja una barra local (`src/barra.html`).
Solo se navegan adentro los dominios de ZAPHUB y su inicio de sesión; todo lo demás va al navegador del sistema (`se_abre_adentro` en `src-tauri/src/lib.rs`).

## Desarrollo

```bash
npm ci
npm run dev        # abre la app en modo desarrollo
npm run build      # arma el instalador
```

Requisitos: Rust estable, Node LTS y, en Windows, las Build Tools de Visual Studio (MSVC).

## Publicar una versión

1. Subir la versión en `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml` y `package.json`.
2. `git tag vX.Y.Z && git push --tags`.
3. GitHub Actions compila Windows y Linux, firma las actualizaciones y publica la *release* con su `latest.json`.

## Licencia

El código es [MIT](LICENSE). El nombre, el logo y los íconos de ZAPHUB y ZAPSTRAL son marcas de ZAPSTRAL y **no** están cubiertos por esa licencia.
