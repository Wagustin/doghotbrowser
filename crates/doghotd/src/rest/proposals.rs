use doghot_rest::Proposal;
use std::sync::{Mutex, OnceLock};

static PROPOSALS: OnceLock<Mutex<Vec<Proposal>>> = OnceLock::new();

fn store() -> &'static Mutex<Vec<Proposal>> {
    PROPOSALS.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn list() -> Vec<Proposal> {
    store()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

pub fn add(proposal: Proposal) {
    let mut items = store()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !items.iter().any(|item| item.id == proposal.id) {
        items.push(proposal);
    }
}

pub fn remove_target(target_id: &str) {
    store()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .retain(|item| item.target_id != target_id);
}

pub fn remove_id(id: &str) {
    store()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .retain(|item| item.id != id);
}
