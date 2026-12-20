//! Mac debug E2E only. Exercise the real handler with a private WebKit data
//! store and packaged assets. No driver, listener, menus or dialog plugins.
use super::*;
use std::{env, fs};

const ID: &str = "com.donaldfilimon.wdbx-studio.offline-check";
const MARKER: &str = "wdbx-ipc-check:";

pub(super) fn run(
    context: tauri::Context<tauri::Wry>,
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let config = context.config();
    if tauri::is_dev()
        || config.identifier != ID
        || !config.app.windows.is_empty()
        || config.app.security.csp.is_none()
        || option_env!("VITE_NATIVE_E2E") != Some("1")
    {
        return Err("requires a private, embedded E2E build with the normal CSP".into());
    }
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [profile, root, mode, stage] = args.as_slice() else {
        return Err("expected --profile DIR --stage STAGE".into());
    };
    let root = PathBuf::from(root);
    let stage = match stage.to_str() {
        Some(value @ ("text" | "image" | "cold" | "blank")) => value.to_owned(),
        _ => return Err("unknown IPC stage".into()),
    };
    let home = PathBuf::from(env::var_os("HOME").ok_or("missing private home")?);
    let parent = home.parent().ok_or("missing profile container")?;
    let store = if stage == "blank" { "other" } else { "current" };
    if profile != "--profile"
        || mode != "--stage"
        || !home.is_absolute()
        || home.file_name().and_then(|n| n.to_str()) != Some("home")
        || home.canonicalize()? != home
        || env::var_os("CFFIXED_USER_HOME").as_deref() != Some(home.as_os_str())
        || root != parent.join(store)
        || root.canonicalize()? != root
        || env::var_os("WDBX_STUDIO_TEST_DATA").as_deref() != Some(root.as_os_str())
        || fs::read_to_string(parent.join("offline-check"))? != ID
    {
        return Err("explicit disposable profile required".into());
    }

    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![native_call, cancel_job])
        .setup(move |app| {
            app.set_activation_policy(tauri::ActivationPolicy::Prohibited);
            app.manage(AppState::open(&root, root.join("unused"))?);
            let init = format!("window.__wdbxOfflineStage = '{stage}';");
            tauri::WebviewWindowBuilder::new(
                app,
                "main",
                tauri::WebviewUrl::App("index.html".into()),
            )
            .visible(false)
            .focused(false)
            .focusable(false)
            .skip_taskbar(true)
            .incognito(true)
            .on_navigation(|url| url.scheme() == "tauri" && url.host_str() == Some("localhost"))
            .initialization_script(init)
            .on_document_title_changed(move |window, title| {
                let Some(receipt) = title.strip_prefix(MARKER) else {
                    return;
                };
                let hidden = matches!(window.is_visible(), Ok(false))
                    && matches!(window.is_focused(), Ok(false));
                let valid = serde_json::from_str::<Value>(receipt)
                    .is_ok_and(|v| v["stage"] == stage && v["ok"] == true);
                println!("{MARKER}{receipt}");
                window.app_handle().exit(i32::from(!hidden || !valid));
            })
            .build()?;
            Ok(())
        })
        .run(context)?;
    Ok(())
}
