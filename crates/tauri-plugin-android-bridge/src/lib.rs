use tauri::{
    plugin::{Builder, TauriPlugin},
    Manager, Runtime,
};
use thiserror::Error;

pub mod models;

#[cfg(desktop)]
mod desktop;
#[cfg(mobile)]
mod mobile;

#[cfg(desktop)]
use desktop::AndroidBridge;
#[cfg(mobile)]
use mobile::AndroidBridge;

pub use models::*;

#[derive(Debug, Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[cfg(mobile)]
    #[error(transparent)]
    PluginInvoke(#[from] tauri::plugin::mobile::PluginInvokeError),
}

pub type Result<T> = std::result::Result<T, Error>;

pub trait AndroidBridgeExt<R: Runtime> {
    fn android_bridge(&self) -> &AndroidBridge<R>;
}

impl<R: Runtime, T: Manager<R>> AndroidBridgeExt<R> for T {
    fn android_bridge(&self) -> &AndroidBridge<R> {
        self.state::<AndroidBridge<R>>().inner()
    }
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("android-bridge")
        .setup(|app, api| {
            #[cfg(mobile)]
            let bridge = mobile::init(app, api)?;
            #[cfg(desktop)]
            let bridge = desktop::init(app, api)?;
            app.manage(bridge);
            Ok(())
        })
        .build()
}
