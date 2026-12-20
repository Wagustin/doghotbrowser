use doghot_proto::{Delta, View};

pub fn delta(previous: &View, current: &View) -> Delta {
    let old: std::collections::BTreeMap<_, _> =
        previous.elements.iter().map(|e| (e.id, e)).collect();
    let new: std::collections::BTreeMap<_, _> =
        current.elements.iter().map(|e| (e.id, e)).collect();
    Delta {
        added: new
            .iter()
            .filter(|(id, _)| !old.contains_key(id))
            .map(|(_, e)| (*e).clone())
            .collect(),
        removed: old
            .keys()
            .filter(|id| !new.contains_key(id))
            .copied()
            .collect(),
        changed: new
            .iter()
            .filter(|(id, e)| old.get(id).is_some_and(|prev| *prev != **e))
            .map(|(_, e)| (*e).clone())
            .collect(),
        state: current.state.clone(),
        pending: current.pending.clone(),
    }
}

pub fn apply_budget(view: &mut View, budget: usize) {
    let mut approx = view.to_lines().chars().count();
    while approx > budget && !view.text.is_empty() {
        let removed = view.text.pop().expect("non-empty");
        approx = approx.saturating_sub(removed.text.chars().count() + removed.role.len() + 16);
    }
    while approx > budget && !view.elements.is_empty() {
        let removed = view.elements.pop().expect("non-empty");
        approx = approx.saturating_sub(removed.name.chars().count() + removed.role.len() + 24);
    }
    while view.to_lines().chars().count() > budget && !view.text.is_empty() {
        view.text.pop();
    }
    while view.to_lines().chars().count() > budget && !view.elements.is_empty() {
        view.elements.pop();
    }
}

pub fn marks_svg(view: &View) -> String {
    view.to_svg()
}
