use super::roles::{attr, string};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub(super) struct DomIndex<'a> {
    pub parents: Vec<i64>,
    pub types: &'a [Value],
    pub names: &'a [Value],
    pub values: &'a [Value],
    pub attrs: &'a [Value],
    pub children: Vec<Vec<usize>>,
    pub clickable: HashSet<usize>,
    pub input_values: HashMap<usize, &'a str>,
    pub text_values: HashMap<usize, &'a str>,
    pub option_selected: HashSet<usize>,
    pub label_for: HashMap<&'a str, usize>,
}

impl<'a> DomIndex<'a> {
    pub fn build(nodes: &'a Value, strings: &'a [Value]) -> Self {
        let types = slice(&nodes["nodeType"]);
        let names = slice(&nodes["nodeName"]);
        let values = slice(&nodes["nodeValue"]);
        let attrs = slice(&nodes["attributes"]);
        let parents: Vec<i64> = slice(&nodes["parentIndex"])
            .iter()
            .map(|v| v.as_i64().unwrap_or(-1))
            .collect();
        let mut children = vec![Vec::new(); parents.len()];
        for (i, &p) in parents.iter().enumerate() {
            if p >= 0 && (p as usize) < children.len() {
                children[p as usize].push(i);
            }
        }
        let mut label_for = HashMap::new();
        for (i, name_v) in names.iter().enumerate() {
            if string(strings, name_v).eq_ignore_ascii_case("label") {
                if let Some(a) = attrs.get(i) {
                    let target = attr(a, strings, "for");
                    if !target.is_empty() {
                        label_for.entry(target).or_insert(i);
                    }
                }
            }
        }
        Self {
            parents,
            types,
            names,
            values,
            attrs,
            children,
            clickable: index_set(&nodes["isClickable"]["index"]),
            input_values: sparse_strings(&nodes["inputValue"], strings),
            text_values: sparse_strings(&nodes["textValue"], strings),
            option_selected: index_set(&nodes["optionSelected"]["index"]),
            label_for,
        }
    }

    pub fn node_type(&self, i: usize) -> Option<u64> {
        self.types.get(i).and_then(Value::as_u64)
    }

    pub fn node_name(&self, i: usize, strings: &'a [Value]) -> &'a str {
        self.names.get(i).map_or("", |v| string(strings, v))
    }

    pub fn node_attrs(&self, i: usize) -> &'a Value {
        self.attrs.get(i).unwrap_or(&Value::Null)
    }

    pub fn is_ancestor(&self, maybe_ancestor: usize, mut node: usize) -> bool {
        while let Some(&p) = self.parents.get(node) {
            if p < 0 {
                return false;
            }
            let pu = p as usize;
            if pu == maybe_ancestor {
                return true;
            }
            if pu == node {
                return false;
            }
            node = pu;
        }
        false
    }

    pub fn descendants(&self, strings: &[Value], index: usize) -> String {
        let mut stack: Vec<usize> = self
            .children
            .get(index)
            .map(|c| c.iter().rev().copied().collect())
            .unwrap_or_default();
        let mut out = String::new();
        while let Some(i) = stack.pop() {
            match self.node_type(i) {
                Some(3) => {
                    let chunk = self.values.get(i).map_or("", |v| string(strings, v)).trim();
                    if !chunk.is_empty() {
                        if !out.is_empty() {
                            out.push(' ');
                        }
                        out.push_str(chunk);
                    }
                }
                Some(1) => {
                    let tag = self.node_name(i, strings);
                    if is_non_content_tag(tag) {
                        continue;
                    }
                    if let Some(kids) = self.children.get(i) {
                        stack.extend(kids.iter().rev().copied());
                    }
                }
                _ => {}
            }
        }
        out
    }

    pub fn label(&self, strings: &[Value], index: usize, attrs: &Value) -> String {
        let id = attr(attrs, strings, "id");
        if !id.is_empty() {
            if let Some(&label_idx) = self.label_for.get(id) {
                return self.descendants(strings, label_idx);
            }
        }
        let mut cur = index;
        while let Some(&p) = self.parents.get(cur) {
            if p < 0 {
                break;
            }
            let pu = p as usize;
            if self.node_name(pu, strings).eq_ignore_ascii_case("label") {
                return self.descendants(strings, pu);
            }
            if pu == cur {
                break;
            }
            cur = pu;
        }
        String::new()
    }

    pub fn selected_option_text(&self, strings: &[Value], select_idx: usize) -> String {
        let mut stack: Vec<usize> = self
            .children
            .get(select_idx)
            .map(|c| c.iter().rev().copied().collect())
            .unwrap_or_default();
        while let Some(i) = stack.pop() {
            if self.option_selected.contains(&i) {
                return self.descendants(strings, i);
            }
            if let Some(kids) = self.children.get(i) {
                stack.extend(kids.iter().rev().copied());
            }
        }
        String::new()
    }
}

pub(super) fn slice(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or(&[])
}

pub(super) fn is_non_content_tag(tag: &str) -> bool {
    tag.eq_ignore_ascii_case("script")
        || tag.eq_ignore_ascii_case("style")
        || tag.eq_ignore_ascii_case("noscript")
        || tag.eq_ignore_ascii_case("template")
}

fn index_set(value: &Value) -> HashSet<usize> {
    slice(value)
        .iter()
        .filter_map(Value::as_u64)
        .map(|i| i as usize)
        .collect()
}

fn sparse_strings<'a>(group: &'a Value, strings: &'a [Value]) -> HashMap<usize, &'a str> {
    let idxs = slice(&group["index"]);
    let vals = slice(&group["value"]);
    idxs.iter()
        .zip(vals)
        .filter_map(|(i, v)| {
            let s = string(strings, v);
            (!s.is_empty()).then_some((i.as_u64()? as usize, s))
        })
        .collect()
}
