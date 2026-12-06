//! ZAPHUB para escritorio: una ventana nativa que abre hub.zapstral.com.
//!
//! Lo que suma sobre la web: bandeja del sistema, arranque con la PC,
//! una sola instancia, recordar el tamaño de la ventana, enlaces externos
//! en el navegador del sistema y actualización automática firmada.

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt as _};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_updater::UpdaterExt;
use url::Url;

const VENTANA: &str = "principal";
const ARG_MINIMIZADO: &str = "--minimizado";

/// Hosts que se abren DENTRO de la app. Todo lo demás (WhatsApp, la web
/// de un comercio, Google Maps…) va al navegador del sistema.
fn se_abre_adentro(url: &Url) -> bool {
    match url.scheme() {
        "tauri" | "about" | "data" | "blob" => return true,
        "http" | "https" => {}
        _ => return false,
    }
    let Some(host) = url.host_str() else { return false };
    // La página local de «sin conexión» (Windows la sirve en http://tauri.localhost).
    if host == "tauri.localhost" {
        return true;
    }
    host == "hub.zapstral.com"
        || host == "clerk.zapstral.com"
        || host == "accounts.zapstral.com"
        || host.ends_with(".clerk.accounts.dev")
        // Login con Google a través de Clerk.
        || host == "accounts.google.com"
        || host.ends_with(".accounts.google.com")
}

fn abrir_afuera(app: &AppHandle, url: &Url) {
    let _ = app.opener().open_url(url.as_str(), None::<&str>);
}

fn mostrar_ventana(app: &AppHandle) {
    if let Some(v) = app.get_webview_window(VENTANA) {
        let _ = v.unminimize();
        let _ = v.show();
        let _ = v.set_focus();
    }
}

static AVISO_BANDEJA: AtomicBool = AtomicBool::new(false);

fn crear_ventana(app: &AppHandle, visible: bool) -> tauri::Result<()> {
    let app_nav = app.clone();
    let app_nueva = app.clone();
    let ventana = WebviewWindowBuilder::new(app, VENTANA, WebviewUrl::App("index.html".into()))
        .title("ZAPHUB")
        .inner_size(1280.0, 800.0)
        .min_inner_size(400.0, 560.0)
        .center()
        .visible(visible)
        .on_navigation(move |url| {
            if se_abre_adentro(url) {
                true
            } else {
                abrir_afuera(&app_nav, url);
                false
            }
        })
        .on_new_window(move |url, _| {
            // target="_blank" o window.open: lo de ZAPHUB se queda en la
            // misma ventana; lo externo va al navegador.
            if se_abre_adentro(&url) {
                if let Some(v) = app_nueva.get_webview_window(VENTANA) {
                    let _ = v.navigate(url);
                }
            } else {
                abrir_afuera(&app_nueva, &url);
            }
            NewWindowResponse::Deny
        })
        .build()?;

    // Cerrar la ventana la esconde en la bandeja: los avisos siguen llegando.
    let app_cierre = app.clone();
    ventana.on_window_event(move |evento| {
        if let WindowEvent::CloseRequested { api, .. } = evento {
            api.prevent_close();
            if let Some(v) = app_cierre.get_webview_window(VENTANA) {
                let _ = v.hide();
            }
            if !AVISO_BANDEJA.swap(true, Ordering::Relaxed) {
                let _ = app_cierre
                    .notification()
                    .builder()
                    .title("ZAPHUB sigue abierto")
                    .body("Queda en la bandeja para avisarte de los pedidos. Para cerrarlo del todo: clic derecho en el ícono → Salir.")
                    .show();
            }
        }
    });
    Ok(())
}

fn crear_bandeja(app: &AppHandle) -> tauri::Result<()> {
    let arranque_activo = app.autolaunch().is_enabled().unwrap_or(false);
    let abrir = MenuItem::with_id(app, "abrir", "Abrir ZAPHUB", true, None::<&str>)?;
    let arranque = CheckMenuItem::with_id(
        app,
        "arranque",
        "Abrir al iniciar la computadora",
        true,
        arranque_activo,
        None::<&str>,
    )?;
    let actualizar =
        MenuItem::with_id(app, "actualizar", "Buscar actualizaciones", true, None::<&str>)?;
    let salir = MenuItem::with_id(app, "salir", "Salir", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &abrir,
            &PredefinedMenuItem::separator(app)?,
            &arranque,
            &actualizar,
            &PredefinedMenuItem::separator(app)?,
            &salir,
        ],
    )?;

    let arranque_item = arranque.clone();
    TrayIconBuilder::with_id("bandeja")
        .icon(app.default_window_icon().cloned().expect("ícono de la app"))
        .tooltip("ZAPHUB")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, evento| match evento.id.as_ref() {
            "abrir" => mostrar_ventana(app),
            "arranque" => {
                let auto = app.autolaunch();
                let activo = auto.is_enabled().unwrap_or(false);
                let _ = if activo { auto.disable() } else { auto.enable() };
                let _ = arranque_item.set_checked(auto.is_enabled().unwrap_or(false));
            }
            "actualizar" => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move { buscar_actualizacion(app, true).await });
            }
            "salir" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|bandeja, evento| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = evento
            {
                mostrar_ventana(bandeja.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

fn avisar(app: &AppHandle, titulo: &str, cuerpo: &str) {
    let _ = app.notification().builder().title(titulo).body(cuerpo).show();
}

/// Busca una versión nueva. Si hay, la baja, la instala y reabre la app.
/// `manual`: lo pidió la persona desde la bandeja, así que se le contesta
/// también cuando no hay nada nuevo o falla.
async fn buscar_actualizacion(app: AppHandle, manual: bool) {
    let actualizador = match app.updater() {
        Ok(a) => a,
        Err(e) => {
            if manual {
                avisar(&app, "No se pudo buscar actualizaciones", &e.to_string());
            }
            return;
        }
    };
    match actualizador.check().await {
        Ok(Some(nueva)) => {
            avisar(
                &app,
                "Actualizando ZAPHUB",
                &format!("Se está instalando la versión {}. La app se reabre sola.", nueva.version),
            );
            if let Err(e) = nueva.download_and_install(|_, _| {}, || {}).await {
                avisar(&app, "No se pudo actualizar ZAPHUB", &e.to_string());
                return;
            }
            app.restart();
        }
        Ok(None) => {
            if manual {
                avisar(
                    &app,
                    "ZAPHUB está al día",
                    &format!("Tenés la versión {}, la más nueva.", app.package_info().version),
                );
            }
        }
        Err(e) => {
            if manual {
                avisar(&app, "No se pudo buscar actualizaciones", &e.to_string());
            }
        }
    }
}

/// La primera vez que se abre, ZAPHUB queda configurado para arrancar con
/// la computadora (escondido en la bandeja). Se apaga desde la bandeja.
fn primera_vez(app: &AppHandle) {
    let Ok(dir) = app.path().app_config_dir() else { return };
    let marca = dir.join("ya-configurado");
    if marca.exists() {
        return;
    }
    let _ = std::fs::create_dir_all(&dir);
    let _ = app.autolaunch().enable();
    let _ = std::fs::write(marca, "1");
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            mostrar_ventana(app);
        }))
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec![ARG_MINIMIZADO]),
        ))
        .setup(|app| {
            let handle = app.handle().clone();
            primera_vez(&handle);
            let minimizado = std::env::args().any(|a| a == ARG_MINIMIZADO);
            crear_ventana(&handle, !minimizado)?;
            crear_bandeja(&handle)?;
            tauri::async_runtime::spawn(async move { buscar_actualizacion(handle, false).await });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("no se pudo abrir ZAPHUB");
}
