//! What agents read about the parameters of the commands and tools: a release build has it
//! as text (`crates/bae-model/command-schemas.txt`), a debug build from the types. Both have
//! to say the same, to the letter.

use std::collections::BTreeMap;
use std::sync::Arc;

use bae_model::{CommandRegistry, DynCommand};
use serde_json::Value;

const FILE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../bae-model/command-schemas.txt"
);

/// Every command of BAE.
fn commands() -> CommandRegistry {
    let mut more = CommandRegistry::new();
    bae_interop_ae::register_commands(&mut more, Arc::new(|_| None)).unwrap();
    bae_interop_ai::register_commands(&mut more).unwrap();
    more.register(bae_script::RunScript::standalone(Arc::default()))
        .unwrap();
    let ids: Vec<String> = more.infos().map(|info| info.id.clone()).collect();
    let more = ids.iter().filter_map(|id| more.get(id).cloned());
    let all: Vec<Arc<dyn DynCommand>> = bae_motion::commands()
        .into_iter()
        .chain(bae_motion::effect::effect_commands(Arc::default()))
        .chain(more)
        .collect();
    bae_agent::agent_registry(all)
}

/// What the file has to say of these.
fn written(schemas: &BTreeMap<String, Value>) -> String {
    let mut lines: BTreeMap<String, Value> = BTreeMap::new();
    for (id, schema) in schemas {
        let mut schema = schema.clone();
        if let Some(Value::Object(types)) = schema.get("$defs") {
            // Two types with one name: the second stays where it is.
            let known =
                |name: &String, ty| lines.get(&format!("$defs/{name}")).is_none_or(|t| t == ty);
            if types.iter().all(|(name, ty)| known(name, ty)) {
                let names = types.keys().cloned().collect::<Vec<_>>();
                let types = types
                    .iter()
                    .map(|(n, ty)| (format!("$defs/{n}"), ty.clone()));
                lines.extend(types.collect::<Vec<_>>());
                schema["$defs"] = names.into();
            }
        }
        lines.insert(id.clone(), schema);
    }
    lines.iter().map(|(id, s)| format!("{id}\t{s}\n")).collect()
}

#[test]
fn the_text_says_what_the_types_say() {
    // A release build has only the text.
    if !cfg!(debug_assertions) {
        return;
    }
    let mut schemas: BTreeMap<String, Value> = BTreeMap::new();
    for tool in bae_agent::tools::builtin_tools() {
        let schema = Value::Object((*tool.input_schema).clone());
        schemas.insert(tool.id, schema);
    }
    for info in commands().infos() {
        let twice = schemas.insert(info.id.clone(), (*info.params_schema).clone());
        assert_eq!(twice, None, "{} is a command and a tool", info.id);
    }
    let want = written(&schemas);
    if std::env::var_os("BAE_WRITE_SCHEMAS").is_some() {
        std::fs::write(FILE, &want).unwrap();
    }

    let have = std::fs::read_to_string(FILE).unwrap().replace("\r\n", "\n");
    // A release build tells an agent the same, to the letter.
    let other: Vec<&String> = schemas
        .iter()
        .filter(|(id, schema)| {
            let read = bae_model::schema_in(&have, id).map(|s| s.to_string());
            read != Some(schema.to_string())
        })
        .map(|(id, _)| id)
        .collect();
    assert!(
        other.is_empty() && have == want,
        "crates/bae-model/command-schemas.txt is not what the commands take: {other:?}.\n\
         Run this and commit the file:\n\n    cargo xtask schemas\n"
    );
}
