use super::*;
use std::io::Cursor;

#[test]
fn counts_only_markers_including_quotes_and_nested_tasks() {
    let source = "> - 日本語\r\n>   + [ ] TODO\r\n\r\n* one\n\n12. two\n\n3) three\n\n- - nested\n";
    assert_eq!(
        markers::markers(&Rope::from_str(source)),
        [
            [1, 3, 1, 0],
            [2, 5, 1, 0],
            [4, 1, 1, 0],
            [6, 1, 3, 1],
            [8, 1, 2, 1],
            [10, 1, 1, 0],
            [10, 3, 1, 0],
        ]
    );
}

#[test]
fn colors_only_the_marker_after_optional_indentation() {
    let text = concat!(
        "    - code\n\n  - bullet\n\n  10. ordered\n\n",
        ">   * quoted\n\n- parent\n   + nested\n\n",
        "~~~\n  - fenced\n~~~\n"
    );
    assert_eq!(
        markers::markers(&Rope::from_str(text)),
        [
            [3, 3, 1, 0],
            [5, 3, 3, 1],
            [7, 5, 1, 0],
            [9, 1, 1, 0],
            [10, 4, 1, 0],
        ]
    );
}

#[test]
fn tabs_count_as_one_source_character_in_quotes_and_nested_items() {
    let text = "- parent\n\t- child\n\n>\t1. quoted\n";
    assert_eq!(
        markers::markers(&Rope::from_str(text)),
        [[1, 1, 1, 0], [2, 2, 1, 0], [4, 3, 2, 1]]
    );
}

#[test]
fn respects_metadata_code_fences_thematic_breaks_and_paragraphs() {
    let text = concat!(
        "---\nitems:\n  - value\n---\n\n",
        "    - indented code\n\n~~~txt\n1) fenced\n~~~\n\n",
        "- - -\n***\n\ntext - value\n2. paragraph continuation\n",
        "3.14\n1234567890. too long\n\\- literal\n",
        "\n---\n\n- real item\n\n---\n",
    );
    let line = text.lines().position(|line| line == "- real item").unwrap();
    assert_eq!(
        markers::markers(&Rope::from_str(text)),
        [[line + 1, 1, 1, 0]]
    );
}

fn send(plugin: &mut Plugin, method: &str, params: Value) -> Vec<Value> {
    let mut out = Vec::new();
    plugin
        .handle(&json!({"method":method,"params":params}), &mut out)
        .unwrap();
    let mut stream = Cursor::new(out);
    std::iter::from_fn(|| wire::read(&mut stream))
        .map(|frame| {
            assert_eq!(frame["method"], "winc/setColors");
            frame["params"].clone()
        })
        .collect()
}

#[test]
fn updates_use_character_coordinates_and_replace_stale_colors() {
    let mut plugin = Plugin::default();
    send(
        &mut plugin,
        "winc/initialize",
        json!({"protocol":1,"settings":{"ordered":"function"}}),
    );
    let first = send(
        &mut plugin,
        "winc/documentOpened",
        json!({"document":9,"revision":0,"text":"😃好\n\n- first"}),
    );
    assert_eq!(first[0]["kinds"], json!(["keyword", "function"]));
    let changed = send(
        &mut plugin,
        "winc/documentChanged",
        json!({"document":9,"revision":3,"baseRevision":0,"changes":[
            {"start":{"line":1,"column":3},"end":{"line":1,"column":3},"text":"\n\n+ new"},
            {"start":{"line":5,"column":1},"end":{"line":5,"column":2},"text":"11)"}
        ]}),
    );
    assert_eq!(changed[0]["data"], json!([3, 1, 1, 0, 5, 1, 3, 1]));
    let recolored = send(
        &mut plugin,
        "winc/settingsChanged",
        json!({"settings":{"unordered":"off","ordered":"string"}}),
    );
    assert_eq!(recolored[0]["revision"], 3);
    assert_eq!(recolored[0]["data"], json!([5, 1, 3, 1]));
    assert_eq!(recolored[0]["kinds"][1], "string");
    assert!(
        send(
            &mut plugin,
            "winc/documentChanged",
            json!({"document":9,"revision":4,"baseRevision":1,"changes":[]})
        )
        .is_empty()
    );
    let empty = send(
        &mut plugin,
        "winc/documentChanged",
        json!({"document":9,"revision":4,"text":"plain"}),
    );
    assert_eq!(empty[0]["data"], json!([]));
    assert!(empty[0].get("lines").is_none());
    send(&mut plugin, "winc/documentClosed", json!({"document":9}));
    assert!(send(&mut plugin, "winc/settingsChanged", json!({"settings":{}})).is_empty());
}

#[test]
fn large_documents_use_bounded_messages_without_splitting_a_line() {
    let doc = Document {
        revision: 1,
        text: Rope::from_str(&("- x\n".repeat(24999) + "- - nested\n")),
    };
    let mut bytes = Vec::new();
    doc.paint(3, &["keyword".into(), "number".into()], &mut bytes)
        .unwrap();
    let mut wire = Cursor::new(bytes);
    let first = wire::read_limited(&mut wire, 1 << 20).unwrap();
    let next = wire::read_limited(&mut wire, 1 << 20).unwrap();
    assert_eq!(first["params"]["data"].as_array().unwrap().len(), 24999 * 4);
    assert_eq!(next["params"]["lines"], json!({"start":25000,"end":25000}));
    assert_eq!(
        next["params"]["data"],
        json!([25000, 1, 1, 0, 25000, 3, 1, 0])
    );
}
