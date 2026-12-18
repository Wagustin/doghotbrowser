use crate::rest::RestController;
use doghot_rest::{Proposal, RestConfig, RestInput, RestMachine};

struct RestCdp;

impl crate::rest::CdpDiscard for RestCdp {
    type Error = std::convert::Infallible;

    fn freeze(&mut self, _: u32) -> Result<(), Self::Error> {
        Ok(())
    }
    fn discard(&mut self, _: u32) -> Result<(), Self::Error> {
        Ok(())
    }
    fn proposal(&mut self, _: Proposal) -> Result<(), Self::Error> {
        Ok(())
    }
}

pub fn start(chromium_pid: i32) {
    tokio::spawn(async move {
        let mut controller =
            RestController::new(RestMachine::new(RestConfig::default()), chromium_pid);
        let mut cdp = RestCdp;
        let started = tokio::time::Instant::now();
        loop {
            let elapsed = started.elapsed().as_millis() as u64;
            let input = RestInput {
                last_agent_ms: 0,
                last_human_ms: 0,
                tabs: Vec::new(),
            };
            if let Err(error) = controller.tick(elapsed, &input, &mut cdp) {
                eprintln!("rest transition failed: {error}");
            }
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rest_config_defaults_are_consistent() {
        assert!(RestConfig::default().deep_after_ms > RestConfig::default().light_after_ms);
        let _ = doghot_rest::RestEffect::PauseBrowser;
    }
}
