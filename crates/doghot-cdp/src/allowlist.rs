#[derive(Clone, Debug, Default)]
pub struct Allowlist;

impl Allowlist {
    pub fn allows(&self, method: &str) -> bool {
        const METHODS: &[&str] = &[
            "Accessibility.getPartialAXTree",
            "Accessibility.queryAXTree",
            "Browser.close",
            "Browser.getVersion",
            "Browser.getWindowForTarget",
            "Browser.setDownloadBehavior",
            "DOM.describeNode",
            "DOM.getDocument",
            "DOM.getNodeForLocation",
            "DOM.querySelectorAll",
            "DOM.setFileInputFiles",
            "DOMSnapshot.captureSnapshot",
            "Page.captureScreenshot",
            "Page.enable",
            "Page.getLayoutMetrics",
            "Page.handleJavaScriptDialog",
            "Page.navigate",
            "Page.bringToFront",
            "Page.setWebLifecycleState",
            "Target.setDiscoverTargets",
            "Target.createTarget",
            "Target.getTargets",
            "Target.activateTarget",
            "Target.closeTarget",
            "Target.attachToTarget",
            "Target.detachFromTarget",
            "Target.setAutoAttach",
            "Memory.simulatePressureNotification",
        ];
        METHODS.contains(&method)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forbidden_methods_never_pass_allowlist() {
        let allow = Allowlist;
        for method in [
            "Runtime.enable",
            "Page.createIsolatedWorld",
            "Console.enable",
            "Page.addScriptToEvaluateOnNewDocument",
            "Emulation.setDeviceMetricsOverride",
            "MadeUp.enable",
        ] {
            assert!(!allow.allows(method), "{method} unexpectedly allowed");
        }
        assert!(allow.allows("Page.navigate"));
        assert!(allow.allows("Page.captureScreenshot"));
    }
}
