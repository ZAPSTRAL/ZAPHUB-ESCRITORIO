//! ZAPHUB para escritorio: una ventana nativa que abre hub.zapstral.com.
//!
//! Lo que suma sobre la web: bandeja del sistema, arranque con la PC,
//! una sola instancia, recordar el tamaño de la ventana, enlaces externos
//! en el navegador del sistema y actualización automática firmada.

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::webview::NewWindowResponse;
use tauri::window::WindowBuilder;
use tauri::{
    AppHandle, LogicalPosition, LogicalSize, Manager, WebviewBuilder, WebviewUrl, Window,
    WindowEvent,
};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt as _};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_updater::UpdaterExt;
use url::Url;

const VENTANA: &str = "principal";
const BARRA: &str = "barra";
const CONTENIDO: &str = "contenido";
const ALTO_BARRA: f64 = 36.0;
const INICIO: &str = "https://hub.zapstral.com/dashboard";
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
    if let Some(v) = app.get_window(VENTANA) {
        let _ = v.unminimize();
        let _ = v.show();
        let _ = v.set_focus();
    }
}

static AVISO_BANDEJA: AtomicBool = AtomicBool::new(false);

/// Ubica la barra arriba y ZAPHUB debajo, ocupando todo el ancho.
fn acomodar_capas(ventana: &Window) {
    let Ok(tamano) = ventana.inner_size() else { return };
    let escala = ventana.scale_factor().unwrap_or(1.0);
    let tamano: LogicalSize<f64> = tamano.to_logical(escala);
    if let Some(barra) = ventana.get_webview(BARRA) {
        let _ = barra.set_position(LogicalPosition::new(0.0, 0.0));
        let _ = barra.set_size(LogicalSize::new(tamano.width, ALTO_BARRA));
        // Windows marca «maximizada» un instante después del cambio de tamaño.
        let ventana = ventana.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(150));
            let maximizada = ventana.is_maximized().unwrap_or(false);
            let _ = barra.eval(format!("window.marcarMaximizada?.({maximizada})"));
        });
    }
    if let Some(contenido) = ventana.get_webview(CONTENIDO) {
        let _ = contenido.set_position(LogicalPosition::new(0.0, ALTO_BARRA));
        let _ = contenido.set_size(LogicalSize::new(
            tamano.width,
            (tamano.height - ALTO_BARRA).max(0.0),
        ));
    }
}

/// Lo que piden los botones ← → ⟳ ⌂ de la barra.
#[tauri::command]
fn navegar(app: AppHandle, accion: String) {
    let Some(contenido) = app.get_webview(CONTENIDO) else { return };
    let _ = match accion.as_str() {
        "atras" => contenido.eval("history.back()"),
        "adelante" => contenido.eval("history.forward()"),
        "recargar" => contenido.eval("location.reload()"),
        "inicio" => contenido.navigate(Url::parse(INICIO).expect("URL de inicio")),
        _ => Ok(()),
    };
}

fn crear_ventana(app: &AppHandle, visible: bool) -> tauri::Result<()> {
    let app_nav = app.clone();
    let app_nueva = app.clone();
    // Sin el marco de Windows: la barra de arriba es nuestra (barra.html).
    let ventana = WindowBuilder::new(app, VENTANA)
        .title("ZAPHUB")
        .inner_size(1280.0, 800.0)
        .min_inner_size(400.0, 560.0)
        .center()
        .decorations(false)
        .shadow(true)
        .visible(visible)
        .build()?;

    let tamano: LogicalSize<f64> = ventana.inner_size()?.to_logical(ventana.scale_factor()?);
    ventana.add_child(
        WebviewBuilder::new(BARRA, WebviewUrl::App("barra.html".into())),
        LogicalPosition::new(0.0, 0.0),
        LogicalSize::new(tamano.width, ALTO_BARRA),
    )?;
    ventana.add_child(
        WebviewBuilder::new(CONTENIDO, WebviewUrl::App("index.html".into()))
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
                    if let Some(v) = app_nueva.get_webview(CONTENIDO) {
                        let _ = v.navigate(url);
                    }
                } else {
                    abrir_afuera(&app_nueva, &url);
                }
                NewWindowResponse::Deny
            }),
        LogicalPosition::new(0.0, ALTO_BARRA),
        LogicalSize::new(tamano.width, (tamano.height - ALTO_BARRA).max(0.0)),
    )?;

    // Cerrar la ventana la esconde en la bandeja: los avisos siguen llegando.
    let app_cierre = app.clone();
    let ventana_eventos = ventana.clone();
    ventana.on_window_event(move |evento| {
        if let WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } = evento {
            acomodar_capas(&ventana_eventos);
        }
        if let WindowEvent::CloseRequested { api, .. } = evento {
            api.prevent_close();
            if let Some(v) = app_cierre.get_window(VENTANA) {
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
        .invoke_handler(tauri::generate_handler![navegar])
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
