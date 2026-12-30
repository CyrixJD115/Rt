use crate::{Handle, app::post_json};
use serde::Serialize;

/// Keyed edits collected by [`Handle::edit_list`].
///
/// Keys are compared as strings, just like [`Handle::list`]. Use stable,
/// nonempty strings or integers. Missing targets are ignored.
pub struct ListEdits(Vec<u8>);

impl ListEdits {
    // Stream tuples into a single JSON array. No per-row Value trees or
    // borrowed application data need to survive the call.
    fn push(&mut self, edit: impl Serialize) {
        self.0.push(if self.0.is_empty() { b'[' } else { b',' });
        serde_json::to_writer(&mut self.0, &edit)
            .unwrap_or_else(|e| panic!("Rt can only show what fits JSON: {e}"));
    }

    fn finish(mut self) -> Option<String> {
        if self.0.is_empty() {
            return None;
        }
        self.0.push(b']');
        Some(String::from_utf8(self.0).expect("JSON is UTF-8"))
    }

    /// Replace an entire row in place, or append it if its key is new.
    /// The row must contain the key field declared by [`Handle::list`].
    pub fn upsert(&mut self, row: impl Serialize) {
        self.push(("upsert", row));
    }

    /// Change just the supplied fields of an existing row. The key field
    /// is ignored. Nested values are replaced as a whole.
    pub fn patch(&mut self, key: impl Serialize, fields: impl Serialize) {
        self.push(("patch", key, fields));
    }

    /// Remove the row with this key.
    pub fn remove(&mut self, key: impl Serialize) {
        self.push(("remove", key));
    }

    /// Move a row immediately before another row. Both keys must exist.
    pub fn move_before(&mut self, key: impl Serialize, before: impl Serialize) {
        self.push(("before", key, before));
    }

    /// Move the row to the end of the model.
    pub fn move_to_end(&mut self, key: impl Serialize) {
        self.push(("end", key));
    }
}

impl Handle {
    /// Send one ordered group of changes to a model declared with [`Self::list`].
    /// The closure runs on the calling thread without a framework lock. Qt
    /// applies the group on its own thread and can notify views between edits.
    /// Keep your Rust data in sync if you later send a full snapshot.
    ///
    /// ```
    /// fn complete(rt: &rt::Handle, key: u32) {
    ///     rt.edit_list("jobs", |rows| {
    ///         rows.patch(key, rt::json!({ "done": true }));
    ///         rows.move_to_end(key);
    ///     });
    /// }
    /// ```
    pub fn edit_list(&self, name: &str, change: impl FnOnce(&mut ListEdits)) {
        let mut edits = ListEdits(Vec::new());
        change(&mut edits);
        if let Some(json) = edits.finish() {
            post_json("edit", name, json);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Value, json};

    #[test]
    fn stream_preserves_order_types_and_escaping() {
        assert!(ListEdits(Vec::new()).finish().is_none());
        let mut edits = ListEdits(Vec::new());
        let key = "tag, \"λ\"\n";
        edits.upsert(json!({"key":key, "value": [false, null]}));
        edits.patch(key, json!({"value": 0}));
        edits.move_before(key, 17);
        edits.move_to_end(17);
        edits.remove(key);
        let actual: Value = serde_json::from_str(&edits.finish().unwrap()).unwrap();
        assert_eq!(
            actual,
            json!([
                ["upsert", {"key":key, "value":[false,null]}],
                ["patch", key, {"value":0}],
                ["before", key, 17], ["end", 17], ["remove", key]
            ])
        );
    }
}
