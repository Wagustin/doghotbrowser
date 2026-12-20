use doghot_proto::Element;
use std::collections::HashMap;

#[derive(Clone, Debug, Default)]
pub struct IdMap {
    doc_url: String,
    map: HashMap<i64, u32>,
    next_id: u32,
}

impl IdMap {
    pub fn assign(&mut self, doc_url: &str, items: &mut [(Option<i64>, Element)]) {
        if self.next_id == 0 {
            self.next_id = 1;
        }
        let all_new = !self.map.is_empty()
            && !items.is_empty()
            && items
                .iter()
                .filter_map(|(k, _)| *k)
                .all(|k| !self.map.contains_key(&k));
        if doc_url != self.doc_url || all_new {
            self.map.clear();
            self.next_id = 1;
            self.doc_url = doc_url.to_owned();
        }
        for (key, el) in items.iter_mut() {
            let id = match *key {
                Some(k) => *self.map.entry(k).or_insert_with(|| {
                    let allocated = self.next_id;
                    self.next_id += 1;
                    allocated
                }),
                None => {
                    let allocated = self.next_id;
                    self.next_id += 1;
                    allocated
                }
            };
            el.id = id;
        }
    }
}
