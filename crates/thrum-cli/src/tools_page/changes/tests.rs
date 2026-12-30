//! A page and an agent at one game, with the broker between them and a made-up game behind it.

use std::{collections::BTreeMap, time::Duration};

use serde_json::{Value, json};
use thrum_test_support::{Scratch, wait::until};

use crate::{
    fs,
    tools_page::{Bridge, Server},
};

const RULES: &str = "#[derive(Settings)]
struct Feel {
    #[slider(4.0..=14.0, default = 8.0)] jump: Num, // how high
    #[slider(1.0..=6.0, default = BASE * 2.0)] speed: Num,
}
fn light(mut entities: Entities) {
    entities.spawn((Transform3d::at(1, 2, 3), Light3d::glow(8).lumens(800)));
}
";

/// A game that holds two settings and a lamp, and does what the link asks of it.
struct Table {
    root: Scratch,
    server: Server,
    values: BTreeMap<String, Value>,
    lamp_lives: bool,
    serial: u64,
}

impl Table {
    fn new() -> Self {
        let root = Scratch::new("changes");
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src/rules.rs"), RULES).unwrap();
        let server = Server::start(
            root.path(),
            true,
            &crate::ProcessEnvironment::default().browser,
        )
        .unwrap();
        let values = [("feel.jump", 8.0), ("feel.speed", 3.0), ("lumens", 800.0)];
        let values = values
            .map(|(key, value)| (key.to_owned(), json!(value)))
            .into();
        server.bridge.joined();
        let table = Self {
            root,
            server,
            values,
            lamp_lives: true,
            serial: 0,
        };
        assert_eq!(table.server.bridge.exchange(&[]), "");
        table
    }

    /// The game's turn: read what was asked, and answer it.
    fn turn(&mut self) {
        let bridge: &Bridge = &self.server.bridge;
        let mut answers = String::new();
        for request in bridge.exchange(&[]).lines() {
            let request: Value = serde_json::from_str(request).unwrap();
            let result = match request["request"].as_str().unwrap() {
                "settings" => {
                    let rows = self.values.iter().filter(|(key, _)| key.contains('.'));
                    let rows = rows.map(|(key, value)| {
                        json!({"key": key, "value": value, "min": 1.0, "max": 14.0, "step": 0.5})
                    });
                    json!({"controls": rows.collect::<Vec<_>>()})
                }
                "entity" | "set_component" if !self.lamp_lives => {
                    let gone = json!({"id": request["id"], "error": "entity is no longer alive"});
                    answers += &gone.to_string();
                    answers.push('\n');
                    continue;
                }
                "entity" => {
                    json!({"components": {"thrum::Light3d": {"lumens": self.values["lumens"], "reach": 8}}})
                }
                "made" => {
                    json!({"made": {"file": "src/rules.rs", "line": 7}, "of_line": 1, "of_prefab": 0})
                }
                "set_setting" => {
                    let key = request["key"].as_str().unwrap().to_owned();
                    let mut accepted = request["value"].clone();
                    // The fake game supplies explicit observations, never a second slider implementation.
                    if accepted == 40.0 {
                        accepted = json!(14.0);
                    }
                    if accepted == 9.6 {
                        accepted = json!(9.5);
                    }
                    if accepted == 0.15 {
                        accepted = json!(0.2);
                    }
                    self.values.insert(key, accepted.clone());
                    json!(thrum_link::EditReceipt {
                        accepted,
                        new_rev: self.serial,
                        applied_tick: 17
                    })
                }
                "set_component" => {
                    self.values
                        .insert("lumens".into(), request["value"].clone());
                    Value::Null
                }
                "resource" => json!({"lit": self.values.get("lit")}),
                "set_resource" => {
                    let field = request["field"][0].as_str().unwrap().to_owned();
                    self.values.insert(field, request["value"].clone());
                    Value::Null
                }
                other => panic!("{other}"),
            };
            answers += &json!({"id": request["id"], "tick": 3, "result": result}).to_string();
            answers.push('\n');
        }
        if !answers.is_empty() {
            assert_eq!(bridge.exchange(answers.as_bytes()), "");
        }
    }

    /// What a client gets for a request.
    fn ask(&mut self, client: &str, mut request: Value) -> Value {
        self.serial += 1;
        request["id"] = self.serial.into();
        let mut requests = vec![request];
        until("an answer", Duration::from_secs(5), || {
            let poll = json!({"client": client, "requests": std::mem::take(&mut requests)});
            let Bridge(broker, told) = &self.server.bridge;
            let events = broker.lock().unwrap().poll(&poll, client == "mcp");
            told.notify_all();
            let mut events = events.unwrap().into_iter();
            let answer = events.find(|event| event["id"] == self.serial);
            if answer.is_none() {
                self.turn();
            }
            answer
        })
    }

    fn set(&mut self, client: &str, key: &str, value: f64) {
        let answer = self.ask(
            client,
            json!({"request": "set_setting", "key": key, "value": value}),
        );
        assert!(answer.get("error").is_none(), "{answer}");
    }

    fn list(&mut self, client: &str) -> Vec<Value> {
        let answer = self.ask(client, json!({"request": "changes"}));
        answer["result"]["changes"].as_array().unwrap().clone()
    }

    fn source(&self) -> String {
        fs::read_to_string(self.root.join("src/rules.rs")).unwrap()
    }
}

#[test]
fn a_page_and_an_agent_see_the_same_changes_and_undo_them_step_by_step() {
    let mut table = Table::new();
    assert_eq!(table.list("page"), [Value::Null; 0]);
    // A slider that is dragged is one step.
    for value in [8.5, 9.0, 9.5] {
        table.set("page", "feel.jump", value);
    }
    let [row] = &table.list("mcp")[..] else {
        panic!("one change")
    };
    assert_eq!(
        (&row["from"], &row["to"], &row["by"]),
        (&json!(8.0), &json!(9.5), &json!("the tools page"))
    );
    assert_eq!(
        (&row["at"], &row["source_says"]),
        (&json!("src/rules.rs:3"), &json!("8.0"))
    );
    let seen = row["change"].clone();

    // Another hand on it is another step, and whoever saw it before that has to look again.
    table.set("mcp", "feel.jump", 12.0);
    let stale = table.ask("page", json!({"request": "undo_change", "change": seen}));
    assert_eq!(stale["error_code"], "changed-since");
    let stale = table.ask("page", json!({"request": "keep_change", "change": seen}));
    assert_eq!(stale["error_code"], "changed-since");
    let row = table.list("page").remove(0);
    assert_eq!(
        (&row["by"], row["steps"].as_array().unwrap().len()),
        (&json!("an agent"), 2)
    );
    table.ask(
        "page",
        json!({"request": "undo_change", "change": row["change"]}),
    );
    assert_eq!(table.values["feel.jump"], 9.5);
    let row = table.list("page").remove(0);
    assert_eq!((&row["by"], &row["to"]), (&json!("you"), &json!(9.5)));
    table.ask(
        "mcp",
        json!({"request": "undo_change", "change": row["change"]}),
    );
    assert_eq!(
        (table.values["feel.jump"].clone(), table.list("page").len()),
        (json!(8.0), 0)
    );

    // Setting it back by hand is no change either.
    table.set("page", "feel.jump", 9.0);
    table.set("page", "feel.jump", 8.0);
    assert_eq!(table.list("page").len(), 0);
    assert_eq!(table.source(), RULES);
}

#[test]
fn a_slider_receipt_outlives_the_page_that_dragged_it() {
    let mut table = Table::new();
    table.set("mcp", "feel.jump", 9.0);
    {
        let mut broker = table.server.bridge.0.lock().unwrap();
        let drag = json!({"id": 7, "request": "set_setting", "key": "feel.jump", "value": 10.0});
        broker
            .poll(&json!({"client":"page","requests":[drag]}), false)
            .unwrap();
        broker
            .poll(&json!({"client":"page","requests":[],"close":true}), false)
            .unwrap();
    }
    table.turn();
    let row = table.list("mcp").remove(0);
    assert_eq!(table.values["feel.jump"], 10.0);
    assert_eq!(row["to"], 10.0);
    assert_eq!(row["by"], "the tools page");
    assert_eq!(row["steps"][1]["from"], 9.0);
    let kept = table.ask(
        "mcp",
        json!({"request":"keep_change","change":row["change"]}),
    );
    assert_eq!(kept["result"]["kept"], "feel.jump");
    assert_eq!(table.source(), RULES.replace("8.0", "10.0"));
}

#[test]
fn a_new_game_retires_only_the_edits_sent_to_the_old_one() {
    let mut table = Table::new();
    table.set("mcp", "feel.jump", 9.0);
    {
        let mut broker = table.server.bridge.0.lock().unwrap();
        let drag = |id, value| {
            json!({"client":"page","requests":[{
                "id":id, "request":"set_setting", "key":"feel.jump", "value":value
            }]})
        };
        broker.poll(&drag(7, 10.0), false).unwrap();
        assert_eq!(broker.outgoing().len(), 1);
        broker.poll(&drag(8, 11.0), false).unwrap();
        broker.joined();
        assert_eq!(broker.changes.taking.len(), 1);
        let events = broker.take_events("page").unwrap();
        assert!(
            events.iter().any(|e| e["event"] == "disconnected"),
            "{events:?}"
        );
    }
    table.turn();
    let row = table.list("mcp").remove(0);
    assert_eq!(row["to"], 11.0);
    let kept = table.ask(
        "mcp",
        json!({"request":"keep_change","change":row["change"]}),
    );
    assert_eq!(kept["result"]["kept"], "feel.jump");
    assert_eq!(table.source(), RULES.replace("8.0", "11.0"));
}

#[test]
fn a_refused_undo_does_not_report_an_existing_setting_as_gone() {
    let mut table = Table::new();
    table.set("page", "feel.jump", 9.0);
    let change = table.list("mcp").remove(0)["change"].clone();
    {
        let mut broker = table.server.bridge.0.lock().unwrap();
        let undo = json!({"id":52, "request":"undo_change", "change":change});
        broker
            .poll(&json!({"client":"mcp","requests":[undo]}), true)
            .unwrap();
        // Another hand on the game panel has changed the setting before undo arrived.
        for article in broker.outgoing() {
            let request: Value = serde_json::from_str(&article).unwrap();
            let id = &request["id"];
            let answer = match request["request"].as_str().unwrap() {
                "settings" => {
                    json!({"id":id,"result":{"controls":[{"key":"feel.jump","value":10.0,"rev":2}]}})
                }
                "set_setting" => json!({"id":id,"error":"setting changed"}),
                other => panic!("{other}"),
            };
            broker.deliver(answer);
        }
        let answer = broker.take_events("mcp").unwrap().pop_front().unwrap();
        assert_eq!(answer["error"], "setting changed", "{answer}");
    }
    assert_eq!(table.list("page")[0]["change"], change);
}

#[test]
fn a_change_is_kept_in_the_source_and_what_cannot_be_says_why() {
    let mut table = Table::new();
    table.set("page", "feel.jump", 9.5);
    table.set("page", "feel.speed", 4.0);
    let lamp = json!({"request": "set_component", "entity": "7", "name": "thrum::Light3d", "field": ["lumens"], "value": 1200});
    table.ask("page", lamp);
    let rows = table.list("page");
    assert_eq!(
        rows.iter()
            .map(|row| row["name"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["feel.jump", "feel.speed", "Light3d.lumens"]
    );
    assert_eq!(
        rows[1]["cannot_keep"],
        "src/rules.rs:4 works it out: BASE * 2.0"
    );
    let keep = |table: &mut Table, at: usize| {
        table.ask(
            "page",
            json!({"request": "keep_change", "change": rows[at]["change"]}),
        )
    };
    let kept = keep(&mut table, 0);
    assert_eq!(
        kept["result"],
        json!({"kept": "feel.jump", "at": "src/rules.rs:3", "from": "8.0", "to": "9.5"})
    );
    assert_eq!(keep(&mut table, 1)["error_code"], "cannot-keep");

    // Half an edit is nobody's to write into.
    let whole = table.source();
    fs::write(
        table.root.join("src/rules.rs"),
        whole.replace("fn light(", "fn light(("),
    )
    .unwrap();
    let broken = keep(&mut table, 2);
    assert!(
        broken["error"]
            .as_str()
            .unwrap()
            .contains("does not read as Rust just now"),
        "{broken}"
    );
    fs::write(table.root.join("src/rules.rs"), whole).unwrap();

    // The maker writes a line above the lamp and another number into it before it is kept.
    let edited = table
        .source()
        .replace("fn light", "// Lamps\nfn light")
        .replace("lumens(800)", "lumens(500)");
    fs::write(table.root.join("src/rules.rs"), edited).unwrap();
    let warned = keep(&mut table, 2);
    assert_eq!(warned["error_code"], "keep-again", "{warned}");
    assert!(
        warned["error"]
            .as_str()
            .unwrap()
            .contains("src/rules.rs:8 says 500 now, and said 800")
    );
    assert!(table.source().contains("lumens(500)"));
    assert_eq!(keep(&mut table, 2)["result"]["to"], "1200");
    let wanted = RULES
        .replace("default = 8.0", "default = 9.5")
        .replace("fn light", "// Lamps\nfn light")
        .replace("lumens(800)", "lumens(1200)");
    assert_eq!(table.source(), wanted);
    let after = table.ask("mcp", json!({"request": "changes"}));
    assert_eq!(after["result"]["changes"].as_array().unwrap().len(), 1);
    assert_eq!(after["result"]["kept"][1]["by"], "the tools page");
}

#[test]
fn a_thing_that_is_gone_says_so_and_undo_takes_it_off_the_list() {
    let mut table = Table::new();
    let lamp = json!({"request": "set_component", "entity": "7", "name": "thrum::Light3d", "field": ["lumens"], "value": 1200});
    table.ask("page", lamp);
    assert_eq!(table.list("page")[0].get("gone"), None);
    table.lamp_lives = false;
    let row = table.list("page").remove(0);
    assert_eq!(
        (&row["gone"], &row["at"]),
        (&json!(true), &json!("src/rules.rs:7"))
    );
    let undone = table.ask(
        "mcp",
        json!({"request": "undo_change", "change": row["change"]}),
    );
    assert_eq!(
        undone["result"],
        json!({"undone": "Light3d.lumens", "gone": true}),
        "{undone}"
    );
    assert_eq!(table.list("page").len(), 0);
}

#[test]
fn the_next_editor_receives_each_revision_even_when_the_value_rounds_back() {
    let mut table = Table::new();
    table.set("page", "feel.jump", 9.0);
    for asked in [9.6, 9.5] {
        table.set("mcp", "feel.jump", asked);
        let mut broker = table.server.bridge.0.lock().unwrap();
        let events = broker.take_events("page").unwrap();
        let event = events.iter().find(|e| e["event"] == "changed").unwrap();
        assert_eq!(event["result"]["to"], 9.5);
        assert_eq!(event["result"]["new_rev"], table.serial);
        assert_eq!(event["result"]["applied_tick"], 17);
    }
    let row = table.list("page").remove(0);
    assert_eq!(row["steps"].as_array().unwrap().len(), 2);
}

#[test]
fn a_change_is_what_the_game_took_and_an_empty_value_is_one_too() {
    let mut table = Table::new();
    table.set("page", "feel.jump", 40.0);
    assert_eq!(table.list("page")[0]["to"], 14.0, "the end of its range");
    table.set("page", "feel.jump", 9.6);
    assert_eq!(table.list("page")[0]["to"], 9.5, "the next of its steps");
    let lit =
        json!({"request": "set_resource", "name": "game::Climb", "field": ["lit"], "value": 3});
    table.ask("mcp", lit);
    let row = table.list("mcp").remove(1);
    assert_eq!(
        (&row["name"], &row["from"], &row["to"]),
        (&json!("Climb.lit"), &Value::Null, &json!(3))
    );
    assert!(row["cannot_keep"].is_string());
    table.ask(
        "mcp",
        json!({"request": "undo_change", "change": row["change"]}),
    );
    assert_eq!(
        (table.values["lit"].clone(), table.list("mcp").len()),
        (Value::Null, 1)
    );
}

#[test]
fn a_full_list_says_that_it_misses_the_next_change() {
    let mut table = Table::new();
    for at in 0..super::MOST {
        let what = super::What::Resource {
            name: "game::Climb".into(),
            field: vec![at.to_string()],
        };
        let mut broker = table.server.bridge.0.lock().unwrap();
        broker.changes.stand.push(super::Change {
            id: 0,
            what,
            accepted_rev: None,
            steps: vec![super::Step {
                rev: 0,
                by: "mcp".into(),
                from: 1.into(),
                to: 2.into(),
            }],
            held: Value::Null,
            made: Value::Null,
            now: None,
            gone: false,
            said: None,
            warned: None,
        });
    }
    let answer = table.ask(
        "mcp",
        json!({"request": "set_setting", "key": "feel.jump", "value": 9}),
    );
    assert!(
        answer["unlisted"].as_str().unwrap().contains("is full"),
        "{answer}"
    );
    let list = table.ask("page", json!({"request": "changes"}));
    let list = &list["result"];
    assert_eq!(list["changes"].as_array().unwrap().len(), super::MOST);
    assert!(
        list["unlisted"].as_str().unwrap().contains("misses 1"),
        "{list}"
    );
}

#[test]
fn keep_uses_the_receipt_even_on_a_decimal_half_step() {
    let mut table = Table::new();
    fs::write(table.root.join("src/rules.rs"),
    "#[derive(Settings)]\nstruct Dial {\n    #[slider(0.0..=1.0, default = 0.0, step = 0.1)] glow: f32,\n}\n").unwrap();
    table.values.insert("dial.glow".into(), json!(0.0));
    let answer = table.ask(
        "page",
        json!({"request":"set_setting","key":"dial.glow","value":0.15,"base_rev":0}),
    );
    assert_eq!(answer["result"]["accepted"], 0.2);
    assert_eq!(answer["result"]["applied_tick"], 17);
    let rows = table.list("mcp");
    assert_eq!(rows[0]["to"], table.values["dial.glow"]);
    assert_eq!(rows[0]["to"], 0.2);
    let kept = table.ask(
        "mcp",
        json!({"request":"keep_change","change":rows[0]["change"]}),
    );
    assert_eq!(kept["result"]["to"], "0.2", "{kept}");
    assert!(table.source().contains("default = 0.2"));
}
