//! The little this app does on the internet, all of it because someone pressed a button.
use std::{sync::LazyLock, time::Duration};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use windows::{
    Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    core::{HSTRING, PCWSTR, w},
};

/// One connection pool for everything, using the encryption built into Windows.
pub fn agent() -> &'static ureq::Agent {
    static AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
        // Trust the certificates Windows trusts, as browsers do.
        let tls = TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build();
        ureq::Agent::config_builder()
            .tls_config(tls)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .build()
            .new_agent()
    });
    &AGENT
}

/// Opens a page in the person's own browser.
pub fn open(url: &str) -> Result<(), String> {
    // Windows would just as happily run a program, so be sure this is a web address.
    if !url.starts_with("https://") {
        return Err("That is not a web address.".into());
    }
    let done = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(url), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    // Anything up to 32 is an error code.
    if done.0 as usize > 32 { Ok(()) } else { Err("Windows could not open your browser.".into()) }
}
