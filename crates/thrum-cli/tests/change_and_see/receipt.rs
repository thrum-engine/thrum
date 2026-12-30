//! A later read can fail after a write has reached the running game.

#[cfg(target_os = "macos")]
#[test]
fn a_revert_reaches_the_game_after_a_partly_delivered_data_save() {
    use super::{Agent, cpu_peer, use_test_host};
    use serde_json::json;
    use std::fs;
    // A reply from the last read cannot undo an earlier successful write.
    let mut missed = Vec::new();
    for (name, tide, hook, stop) in [
        ("content", true, false, "refuse-status"),
        ("shaders", false, true, "refuse-status"),
        ("content", true, true, "refuse-shader"),
    ] {
        let mut agent = Agent::new();
        let base = agent.game.0.clone();
        use_test_host(&base);
        fs::create_dir(base.join("assets/content")).unwrap();
        let original = "Tide(height:1)";
        let sea = "fn shade_sprite(s:SpriteSample)->vec4f{return s.color;}";
        let write = |path: &str, text: &str| fs::write(base.join(path), text).unwrap();
        let read = |path: &str| fs::read_to_string(base.join(path)).unwrap();
        let data = "assets/content/tide.ron";
        let shader = "assets/sea.wgsl";
        write(data, original);
        write(shader, sea);
        write("installed-tide", original);
        write("installed-hook", sea);
        let peer = cpu_peer(&base);
        let started = agent.call("start", &json!({"target":"offscreen"}));
        assert_eq!(started["status"]["tick"], 19, "{started}");
        if tide {
            write(data, "Tide(height:2)");
        }
        if hook {
            write(
                shader,
                "fn shade_sprite(s:SpriteSample)->vec4f{return s.color.bgra;}",
            );
        }
        write(stop, "");
        let failed = agent.call("reload", &json!({}));
        fs::remove_file(base.join(stop)).unwrap();
        assert!(failed["error"].is_string(), "{failed}");
        assert_eq!(read("installed-tide") != original, tide);
        assert_eq!(
            read("installed-hook") != sea,
            hook && stop == "refuse-status"
        );

        // A later rejected edit cannot make a partially installed save certain.
        write(shader, "broken");
        let broken = agent.call("reload", &json!({}));
        assert_eq!(broken["error_code"], "T0617", "{broken}");
        write(data, original);
        write(shader, sea);
        let repair = agent.call("reload", &json!({}));
        let settled = agent.call("reload", &json!({}));
        agent.call("stop", &json!({}));
        peer.join().unwrap();
        let content_back = read("installed-tide") == original;
        let hook_back = read("installed-hook") == sea;
        if !content_back
            || !hook_back
            || failed["error_code"] != "reload-unconfirmed"
            || broken["unconfirmed"] != true
            || repair["reloaded"] != json!([name])
            || repair["compiled_units"] != 0
            || settled["reloaded"] != json!([])
        {
            missed.push(json!({"write":name,"stop":stop,"content_back":content_back,
              "shader_back":hook_back,"failure":failed["error_code"],"pending":broken["unconfirmed"],
              "repair":repair["reloaded"],"settled":settled["reloaded"]}));
        }
    }
    assert!(missed.is_empty(), "data repair: {}", json!(missed));
}
