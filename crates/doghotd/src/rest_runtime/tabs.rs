use crate::driver::{DriverHandle, Tab, TabList};
use doghot_rest::{Proposal, TabInfo};
use serde_json::{json, Value};

pub(super) struct RestTabs {
    pub(super) driver: DriverHandle,
}

impl crate::rest::CdpDiscard for RestTabs {
    type Error = String;

    async fn freeze(&mut self, target_id: &str) -> Result<(), Self::Error> {
        self.driver.freeze_tab(target_id).await
    }

    async fn discard(&mut self, target_id: &str) -> Result<(), Self::Error> {
        let result = self.driver.close_tab(target_id).await;
        crate::rest::proposals::remove_target(target_id);
        result
    }

    async fn proposal(&mut self, proposal: Proposal) -> Result<(), Self::Error> {
        crate::rest::proposals::add(proposal);
        Ok(())
    }
}

pub(super) fn build_tabs(
    list: &TabList,
    renderer_mb: u64,
    human_control: bool,
    active: &str,
    pinned: bool,
) -> Vec<TabInfo> {
    let pages: Vec<&Tab> = list.pages().collect();
    // Only the total is measured, so share it out; the whole sum on every tab
    // would make them all look too heavy.
    let each_mb = renderer_mb / pages.len().max(1) as u64;
    pages
        .into_iter()
        .enumerate()
        .map(|(index, tab)| TabInfo {
            id: index as u32,
            target_id: tab.id.clone(),
            active: tab.id == active,
            human_control,
            pinned,
            memory_mb: each_mb,
            ..Default::default()
        })
        .collect()
}

pub fn pending() -> Vec<Proposal> {
    crate::rest::proposals::list()
}

pub fn pending_json() -> Vec<Value> {
    pending()
        .into_iter()
        .map(|p| {
            json!({
                "id": p.id, "tab": p.tab, "target_id": p.target_id,
                "expires_at_ms": p.expires_at_ms, "reason": p.reason
            })
        })
        .collect()
}

pub async fn answer(driver: &DriverHandle, id: &str, decision: &str) -> Result<String, String> {
    let proposal = pending()
        .into_iter()
        .find(|item| item.id == id)
        .ok_or("proposal not found or expired")?;
    match decision {
        "keep" => {}
        "close" => driver.close_tab(&proposal.target_id).await?,
        _ => return Err("answer must be keep or close".into()),
    }
    crate::rest::proposals::remove_id(id);
    Ok(format!("proposal {id}: {decision}"))
}

#[cfg(test)]
mod tests {
    use super::{build_tabs, Tab, TabList};

    #[test]
    fn memory_is_shared_and_the_attached_tab_is_the_active_one() {
        let tab = |id: &str, page: bool| Tab {
            id: id.into(),
            page,
            ..Default::default()
        };
        let list = TabList {
            tabs: vec![tab("a", true), tab("w", false), tab("b", true)],
            ..Default::default()
        };
        let tabs = build_tabs(&list, 900, false, "b", false);
        assert_eq!(tabs.len(), 2);
        assert!(!tabs[0].active && tabs[1].active);
        assert_eq!(tabs[0].memory_mb, 450);
    }
}
