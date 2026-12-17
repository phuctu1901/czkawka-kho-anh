//! Keeps macOS from napping the app while it indexes or analyses photos.
//!
//! App Nap lowers the priority of an app whose window is hidden or in the background (nice 5, throttled I/O and
//! timers), which made background work crawl as soon as the user switched to another app.

/// Background work the user asked for is running; macOS does not nap the app until this is dropped.
pub struct Activity {
    #[cfg(target_os = "macos")]
    token: objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn objc2::runtime::NSObjectProtocol>>,
}

impl Activity {
    pub fn begin(reason: &str) -> Self {
        #[cfg(target_os = "macos")]
        {
            use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};
            let token = NSProcessInfo::processInfo().beginActivityWithOptions_reason(
                NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
                &NSString::from_str(reason),
            );
            Self { token }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = reason;
            Self {}
        }
    }
}

#[cfg(target_os = "macos")]
impl Drop for Activity {
    fn drop(&mut self) {
        // SAFETY: the token is the object `beginActivityWithOptions:reason:` returned.
        unsafe { objc2_foundation::NSProcessInfo::processInfo().endActivity(&self.token) };
    }
}
