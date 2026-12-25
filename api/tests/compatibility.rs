//! Checks that apps that are already installed can use the API, until the first number of its
//! version changes.
//!
//! `api/openapi.json` describes the API of the last release. `just release` writes it again.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

const RELEASED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/openapi.json");

#[test]
fn installed_apps_still_work() {
    let new = serde_json::to_value(api::openapi()).unwrap();
    if std::env::var_os("UPDATE_OPENAPI").is_some() {
        let text = serde_json::to_string_pretty(&new).unwrap() + "\n";
        std::fs::write(RELEASED, text).unwrap();
        return;
    }
    let old: Value = serde_json::from_str(&std::fs::read_to_string(RELEASED).unwrap()).unwrap();
    let major = |api: &Value| {
        let version = api["info"]["version"].as_str().unwrap();
        version.split('.').next().unwrap().to_owned()
    };
    let breaks = breaks(&old, &new);
    assert!(
        major(&old) != major(&new) || breaks.is_empty(),
        "apps of the last release would no longer work:\n- {}\n\
         Either keep what they rely on, or change the first number of the version in Cargo.toml.",
        breaks.join("\n- ")
    );
}

/// Who reads a value: it must understand all that the other one writes.
#[derive(Clone, Copy, PartialEq)]
enum Reader {
    /// What the server answers.
    App,
    /// What it is asked.
    Server,
}

struct Comparison<'a> {
    old: &'a Value,
    new: &'a Value,
    /// Schemas may contain themselves.
    comparing: BTreeSet<(String, String)>,
}

/// What an app made for `old` could not do anymore with `new`.
fn breaks(old: &Value, new: &Value) -> Vec<String> {
    let mut comparison = Comparison {
        old,
        new,
        comparing: BTreeSet::new(),
    };
    let mut breaks = Vec::new();
    for (path, methods) in old["paths"].as_object().unwrap() {
        for (method, before) in methods.as_object().unwrap() {
            let route = format!("{method} {path}");
            match new["paths"][path].get(method) {
                Some(after) => breaks.extend(comparison.operation(&route, before, after)),
                None => breaks.push(format!("{route} is gone")),
            }
        }
    }
    breaks
}

impl Comparison<'_> {
    fn operation(&mut self, route: &str, old: &Value, new: &Value) -> Vec<String> {
        let mut breaks = Vec::new();
        let known = list(&old["parameters"]);
        for parameter in list(&new["parameters"]) {
            let before = known.iter().find(|it| it["name"] == parameter["name"]);
            let was_required = before.is_some_and(|it| it["required"] == true);
            if parameter["required"] == true && !was_required {
                breaks.push(format!("{route} needs {}", parameter["name"]));
            }
            if let Some(before) = before {
                let name = format!("{route} {}", parameter["name"]);
                let (old, new) = (&before["schema"], &parameter["schema"]);
                breaks.extend(self.schema(&name, old, new, Reader::Server));
            }
        }

        const JSON: &str = "application/json";
        let (before, after) = (&old["requestBody"], &new["requestBody"]);
        if before.is_null() && after["required"] == true {
            breaks.push(format!("{route} needs a body"));
        }
        if let Some(before) = before["content"].get(JSON) {
            let after = &after["content"][JSON]["schema"];
            breaks.extend(self.schema(route, &before["schema"], after, Reader::Server));
        }
        for (status, before) in old["responses"].as_object().unwrap() {
            // All errors are written the same way.
            if !status.starts_with('2') {
                continue;
            }
            let Some(after) = new["responses"].get(status) else {
                breaks.push(format!("{route} no longer answers {status}"));
                continue;
            };
            if let Some(before) = before["content"].get(JSON) {
                let after = &after["content"][JSON]["schema"];
                breaks.extend(self.schema(route, &before["schema"], after, Reader::App));
            }
        }
        breaks
    }

    fn schema(&mut self, at: &str, old: &Value, new: &Value, reader: Reader) -> Vec<String> {
        let pair = (old.to_string(), new.to_string());
        let is_reference = old.get("$ref").is_some() && new.get("$ref").is_some();
        if is_reference && !self.comparing.insert(pair.clone()) {
            return Vec::new();
        }
        let breaks = self.resolved(at, old, new, reader);
        if is_reference {
            self.comparing.remove(&pair);
        }
        breaks
    }

    fn resolved(&mut self, at: &str, old: &Value, new: &Value, reader: Reader) -> Vec<String> {
        let (old, new) = (variants(self.old, old), variants(self.new, new));
        if let ([old], [new]) = (&old[..], &new[..]) {
            return self.variant(at, old, new, reader);
        }
        // Each one that is written must be read as one of the others.
        let mut breaks = Vec::new();
        let written = if reader == Reader::App { &new } else { &old };
        for variant in written {
            let is_read = match reader {
                Reader::App => {
                    (old.iter()).any(|old| self.variant(at, old, variant, reader).is_empty())
                }
                Reader::Server => {
                    (new.iter()).any(|new| self.variant(at, variant, new, reader).is_empty())
                }
            };
            if !is_read {
                breaks.push(format!("{at}: this is not understood: {}", variant.name()));
            }
        }
        breaks
    }

    fn variant(&mut self, at: &str, old: &Schema, new: &Schema, reader: Reader) -> Vec<String> {
        // Something else than what it was, or anything at all.
        let (read, written) = match reader {
            Reader::App => (old, new),
            Reader::Server => (new, old),
        };
        let mut breaks = Vec::new();
        if let Some(read) = &read.kind
            && written.kind.as_ref() != Some(read)
            && !(read == "number" && written.kind.as_deref() == Some("integer"))
        {
            breaks.push(format!(
                "{at} was {old}, and is {new}",
                old = old.name(),
                new = new.name()
            ));
            return breaks;
        }
        if let Some(read) = &read.values {
            let is_known = |value: &Value| read.contains(value);
            match &written.values {
                Some(written) if written.iter().all(is_known) => {}
                _ => breaks.push(format!("{at} has other values: {}", written.name())),
            }
        }
        for (name, before) in &old.properties {
            let at = format!("{at}.{name}");
            match new.properties.get(name) {
                Some(after) => breaks.extend(self.schema(&at, before, after, reader)),
                None => breaks.push(format!("{at} is gone")),
            }
        }
        for name in read.required.difference(&written.required) {
            // Otherwise it is already told.
            if new.properties.contains_key(name) {
                breaks.push(format!("{at}.{name} is needed, but may be missing"));
            }
        }
        for (old, new) in [(&old.items, &new.items), (&old.others, &new.others)] {
            if let (Some(old), Some(new)) = (old, new) {
                breaks.extend(self.schema(&format!("{at}[]"), old, new, reader));
            }
        }
        breaks
    }
}

/// What a value can be, once references are followed.
#[derive(Default, Clone)]
struct Schema {
    kind: Option<String>,
    values: Option<Vec<Value>>,
    properties: BTreeMap<String, Value>,
    required: BTreeSet<String>,
    items: Option<Value>,
    /// Of an object whose keys are free.
    others: Option<Value>,
}

impl Schema {
    fn name(&self) -> String {
        if let Some(values) = &self.values {
            return json!(values).to_string();
        }
        // The property that tells variants apart, if any.
        let tag = self.properties.values().find_map(|it| it.get("enum"));
        let kind = self.kind.as_deref().unwrap_or("anything");
        tag.map_or_else(|| kind.to_owned(), |tag| format!("{kind} {tag}"))
    }

    /// Both at once.
    fn and(mut self, other: Self) -> Self {
        self.properties.extend(other.properties);
        self.required.extend(other.required);
        Self {
            kind: self.kind.or(other.kind),
            values: self.values.or(other.values),
            items: self.items.or(other.items),
            others: self.others.or(other.others),
            ..self
        }
    }
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// The schemas that a value can follow, in an API.
fn variants(api: &Value, schema: &Value) -> Vec<Schema> {
    if let Some(reference) = schema.get("$ref") {
        let pointer = reference.as_str().unwrap().strip_prefix('#').unwrap();
        return variants(api, api.pointer(pointer).unwrap());
    }
    let mut known = vec![Schema::default()];
    for part in list(&schema["allOf"]) {
        let part = variants(api, part);
        let both = |one: &Schema| {
            part.iter()
                .map(|other| one.clone().and(other.clone()))
                .collect()
        };
        known = known.iter().flat_map::<Vec<_>, _>(both).collect();
    }
    for choice in ["oneOf", "anyOf"] {
        if let Some(choices) = schema.get(choice) {
            let choices: Vec<_> = list(choices)
                .iter()
                .flat_map(|it| variants(api, it))
                .collect();
            let both = |one: &Schema| {
                choices
                    .iter()
                    .map(|it| one.clone().and(it.clone()))
                    .collect()
            };
            known = known.iter().flat_map::<Vec<_>, _>(both).collect();
        }
    }
    let own = |kind: Option<&str>| Schema {
        kind: kind.map(str::to_owned),
        values: schema.get("enum").map(|values| list(values).to_vec()),
        properties: schema["properties"]
            .as_object()
            .map(|it| {
                it.iter()
                    .map(|(name, it)| (name.clone(), it.clone()))
                    .collect()
            })
            .unwrap_or_default(),
        required: list(&schema["required"])
            .iter()
            .map(|name| name.as_str().unwrap().to_owned())
            .collect(),
        items: schema.get("items").cloned(),
        others: schema.get("additionalProperties").cloned(),
    };
    let own: Vec<Schema> = match &schema["type"] {
        // Such as a string or null.
        Value::Array(kinds) => kinds.iter().map(|kind| own(kind.as_str())).collect(),
        kind => vec![own(kind.as_str())],
    };
    let both = |one: &Schema| own.iter().map(|it| one.clone().and(it.clone())).collect();
    known.iter().flat_map::<Vec<_>, _>(both).collect()
}

/// An API with a single route, which is sent and answers this.
fn api_of(sent: &Value, answered: &Value) -> Value {
    let content = |schema: &Value| json!({ "application/json": { "schema": schema } });
    json!({
        "paths": { "/a": { "post": {
            "requestBody": { "content": content(sent), "required": true },
            "responses": { "200": { "content": content(answered) } },
        } } },
        "components": { "schemas": { "Tree": {
            "type": "object",
            "properties": { "leaves": {
                "type": "array",
                "items": { "$ref": "#/components/schemas/Tree" },
            } },
        } } },
    })
}

#[test]
fn what_breaks_apps_is_found() {
    let object = |properties: Value, required: Value| json!({ "type": "object", "properties": properties, "required": required });
    let text = json!({ "type": "string" });
    let maybe = json!({ "type": ["string", "null"] });
    let one = object(json!({ "a": text }), json!(["a"]));
    let optional = object(json!({ "a": text }), json!([]));
    let two = object(json!({ "a": text, "b": text }), json!(["a", "b"]));
    let more = object(json!({ "a": text, "b": text }), json!(["a"]));
    let few = json!({ "type": "string", "enum": ["x"] });
    let many = json!({ "type": "string", "enum": ["x", "y"] });
    let tagged = |tag: &str| {
        object(
            json!({ "type": { "type": "string", "enum": [tag] } }),
            json!(["type"]),
        )
    };
    let (either, both) = (
        json!({ "oneOf": [tagged("x")] }),
        json!({ "oneOf": [tagged("x"), tagged("y")] }),
    );
    let tree = json!({ "$ref": "#/components/schemas/Tree" });
    let number = json!({ "type": "integer" });

    // Whether it can be sent as before, and read as before.
    for (old, new, is_sent, is_read) in [
        (&one, &one, true, true),
        (&tree, &tree, true, true),
        (&one, &more, true, true),
        (&one, &two, false, true),
        (&two, &one, false, false),
        (&one, &optional, true, false),
        (&optional, &one, false, true),
        (&text, &number, false, false),
        (&text, &maybe, true, false),
        (&maybe, &text, false, true),
        (&few, &many, true, false),
        (&many, &few, false, true),
        (&either, &both, true, false),
        (&both, &either, false, true),
    ] {
        let found = breaks(&api_of(old, &text), &api_of(new, &text));
        assert_eq!(found.is_empty(), is_sent, "sent {old} {new}: {found:?}");
        let found = breaks(&api_of(&text, old), &api_of(&text, new));
        assert_eq!(found.is_empty(), is_read, "read {old} {new}: {found:?}");
    }

    let api = api_of(&text, &text);
    let empty = json!({ "paths": {} });
    assert_eq!(breaks(&api, &empty), ["post /a is gone"]);
    assert!(breaks(&empty, &api).is_empty());
}
