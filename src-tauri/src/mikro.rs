//! Mikrofon-Freigabe für Novas eigenes Fenster.
//!
//! Novas Ohr läuft in der Oberfläche (WebView2). Die fragt für das Mikrofon normalerweise einmal mit einem kleinen
//! Fenster nach und merkt sich die Antwort. Geht diese Frage unter (Fenster klein, weggeklickt) oder steht noch ein
//! altes „Blockieren“ im Profil, ist Nova taub. Deshalb setzt Nova die Freigabe für die eigene Oberfläche selbst –
//! nur für das Mikrofon und nur für die eigene Adresse. Die Windows-Datenschutzeinstellung bleibt davon unberührt:
//! Ist das Mikrofon dort für Apps gesperrt, kann und soll Nova das nicht umgehen.

use tauri::webview::{PermissionKind, PermissionResponse};

/// Adresse, unter der Novas Oberfläche läuft (siehe `ui_url` in main.rs).
pub const HERKUNFT: &str = "http://nova.localhost";

/// Antwort auf eine Anfrage der Oberfläche: Mikrofon ja, alles andere bleibt beim Standard.
pub fn anfrage(art: PermissionKind) -> PermissionResponse {
    match art {
        PermissionKind::Microphone => PermissionResponse::Allow,
        _ => PermissionResponse::Default,
    }
}

/// Setzt die Mikrofon-Freigabe im Profil der Oberfläche auf „erlaubt“ (überschreibt auch ein altes „Blockieren“).
#[cfg(windows)]
pub fn freigeben(fenster: &tauri::WebviewWindow) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Profile4, ICoreWebView2_13, COREWEBVIEW2_PERMISSION_KIND_MICROPHONE, COREWEBVIEW2_PERMISSION_STATE_ALLOW,
    };
    use webview2_com::SetPermissionStateCompletedHandler;
    use windows_core::{Interface, HSTRING};

    let ergebnis = fenster.with_webview(|wv| {
        let setzen = || -> windows_core::Result<()> {
            // SAFETY: Aufruf auf dem Fenster-Thread mit gültigen COM-Zeigern aus dem laufenden WebView2.
            unsafe {
                let profil = wv.controller().CoreWebView2()?.cast::<ICoreWebView2_13>()?.Profile()?.cast::<ICoreWebView2Profile4>()?;
                let fertig = SetPermissionStateCompletedHandler::create(Box::new(|ergebnis| {
                    match ergebnis {
                        Ok(()) => log::info!("Mikrofon-Freigabe für die Oberfläche gesetzt"),
                        Err(e) => log::warn!("Mikrofon-Freigabe nicht gesetzt: {e}"),
                    }
                    Ok(())
                }));
                profil.SetPermissionState(
                    COREWEBVIEW2_PERMISSION_KIND_MICROPHONE,
                    &HSTRING::from(HERKUNFT),
                    COREWEBVIEW2_PERMISSION_STATE_ALLOW,
                    &fertig,
                )
            }
        };
        if let Err(e) = setzen() {
            log::warn!("Mikrofon-Freigabe: {e}");
        }
    });
    if let Err(e) = ergebnis {
        log::warn!("Mikrofon-Freigabe: {e}");
    }
}

#[cfg(not(windows))]
pub fn freigeben(_fenster: &tauri::WebviewWindow) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nur_das_mikrofon_wird_freigegeben() {
        assert!(matches!(anfrage(PermissionKind::Microphone), PermissionResponse::Allow));
        for art in [PermissionKind::Camera, PermissionKind::Geolocation, PermissionKind::Notifications, PermissionKind::DisplayCapture] {
            assert!(matches!(anfrage(art), PermissionResponse::Default), "{art:?} darf nicht still erlaubt werden");
        }
        assert!(ui_herkunft_passt());
    }

    fn ui_herkunft_passt() -> bool {
        HERKUNFT.starts_with("http://") && !HERKUNFT.ends_with('/')
    }
}
