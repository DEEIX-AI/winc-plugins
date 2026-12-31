//! 通过页面进行编辑、运行和保存，内核记录收到的内容。

use serde_json::{Value, json};
use winc_plugin::{Cancel, Id, Incoming, Request, RpcError};

use super::fixtures::*;
use crate::env::{Env, Event};
use crate::kernel::Event as KernelEvent;
use crate::lang::tr;
use crate::msg::Msg;
use crate::page::Page;
use crate::server::Server;

fn notification(method: &str, params: Value) -> Event {
    Event::Host(Incoming::Notification {
        method: method.to_owned(),
        params,
    })
}

fn request(id: i64, method: &str, params: Value) -> Event {
    Event::Host(Incoming::Request(Request {
        id: Id::Number(id),
        method: method.to_owned(),
        params,
        cancel: Cancel::default(),
    }))
}

fn error_reply(code: i32) -> Event {
    Event::Reply(0, Err(RpcError::new(code, "failed")))
}

fn choose(page: &mut Page, env: &mut Env, key: &str, action: &str, version: u64) {
    let (menu, options) = page.menus[key].clone();
    let value = options
        .iter()
        .position(|o| *o == action)
        .expect("the option exists");
    page.event(
        env,
        "winc/change",
        &json!({"id": menu["id"], "value": value, "version": version}),
    );
}

#[test]
fn a_failed_dependency_stops_the_queue_and_run_all_repeats_finished_cells() {
    let mut page = page(RAW);
    let (mut env, _) = env();
    let first = page.book_mut().insert_cell(0, "code", "准备").unwrap();
    let sent = running(&mut page);
    page.show(&mut env, 0, true, false, None).unwrap();
    page.run(
        &mut env,
        &[(first.clone(), "准备".to_owned())],
        false,
        false,
    );
    page.run(
        &mut env,
        &[("x".to_owned(), "初始值".to_owned())],
        false,
        false,
    );
    page.pump(&mut env);
    finish(
        &mut page,
        &mut env,
        "run1",
        json!({"status": "error", "ename": "ValueError", "execution_count": 1}),
    );
    page.pump(&mut env);
    assert_eq!(sent.borrow().code, ["准备"]);
    assert_eq!(page.prompt(page.book().cell("x").unwrap()), "1");
    assert_eq!(
        page.book().cell("x").unwrap().outputs[0]["text"],
        "原始输出"
    );
    assert!(!page.has_queue());

    page.run(
        &mut env,
        &[(first.clone(), "准备".to_owned())],
        false,
        false,
    );
    page.run(
        &mut env,
        &[("x".to_owned(), "初始值".to_owned())],
        false,
        false,
    );
    page.pump(&mut env);
    finish(
        &mut page,
        &mut env,
        "run2",
        json!({"status": "ok", "execution_count": 2}),
    );
    page.pump(&mut env);
    // 依赖的单元格运行期间，全部运行只请求那些尚未处于等待的单元格。
    page.command(&mut env, "run-all");
    page.pump(&mut env);
    finish(
        &mut page,
        &mut env,
        "run3",
        json!({"status": "ok", "execution_count": 3}),
    );
    page.pump(&mut env);
    finish(
        &mut page,
        &mut env,
        "run4",
        json!({"status": "ok", "execution_count": 4}),
    );
    page.pump(&mut env);
    assert_eq!(sent.borrow().code, ["准备", "准备", "初始值", "准备"]);
    assert!(!page.has_queue());
}

#[test]
fn run_above_and_below_take_code_cells_on_that_side() {
    let mut page = page(
        &json!({
            "nbformat": 4,
            "metadata": {},
            "nbformat_minor": 5,
            "cells": [
                {"id": "a", "cell_type": "code", "metadata": {}, "source": "A",
                    "outputs": [], "execution_count": null},
                {"id": "m", "cell_type": "markdown", "metadata": {}, "source": "M"},
                {"id": "b", "cell_type": "code", "metadata": {}, "source": "B",
                    "outputs": [], "execution_count": null},
                {"id": "c", "cell_type": "code", "metadata": {}, "source": "C",
                    "outputs": [], "execution_count": null},
                {"id": "n", "cell_type": "markdown", "metadata": {}, "source": "N"}
            ]
        })
        .to_string(),
    );
    let (mut env, _) = env_with(json!({}));
    let sent = running(&mut page);
    page.show(&mut env, 0, true, false, None).unwrap();
    assert!(!page.menus["a"].1.contains(&"runAbove"));
    assert!(!page.menus["c"].1.contains(&"runBelow"));

    choose(&mut page, &mut env, "b", "runAbove", 1);
    page.pump(&mut env);
    assert_eq!(sent.borrow().code, ["A"]);
    finish(
        &mut page,
        &mut env,
        "run1",
        json!({"status": "ok", "execution_count": 1}),
    );
    page.pump(&mut env);
    assert!(!page.has_queue());

    choose(&mut page, &mut env, "b", "runBelow", 2);
    page.pump(&mut env);
    assert_eq!(sent.borrow().code, ["A", "B"]);
    finish(
        &mut page,
        &mut env,
        "run2",
        json!({"status": "ok", "execution_count": 2}),
    );
    page.pump(&mut env);
    finish(
        &mut page,
        &mut env,
        "run3",
        json!({"status": "ok", "execution_count": 3}),
    );
    page.pump(&mut env);
    assert_eq!(sent.borrow().code, ["A", "B", "C"]);
    assert!(!page.has_queue());
}

#[test]
fn running_across_cells_uses_the_text_in_the_editors() {
    let mut page = page(
        &json!({
            "nbformat": 4,
            "metadata": {},
            "nbformat_minor": 5,
            "cells": [
                {"id": "a", "cell_type": "code", "metadata": {}, "source": "A",
                    "outputs": [], "execution_count": null},
                {"id": "b", "cell_type": "code", "metadata": {}, "source": "B",
                    "outputs": [], "execution_count": null},
                {"id": "c", "cell_type": "code", "metadata": {}, "source": "C",
                    "outputs": [], "execution_count": null}
            ]
        })
        .to_string(),
    );
    let (mut env, _) = env_with(json!({}));
    let sent = running(&mut page);
    page.show(&mut env, 0, true, false, None).unwrap();
    let editor = page.name("b", "src");
    page.event(
        &mut env,
        "winc/input",
        &json!({"id": editor, "value": "B2", "version": 1}),
    );
    choose(&mut page, &mut env, "c", "runAbove", 2);
    page.pump(&mut env);
    assert_eq!(sent.borrow().code, ["A"]);
    finish(
        &mut page,
        &mut env,
        "run1",
        json!({"status": "ok", "execution_count": 1}),
    );
    page.pump(&mut env);
    assert_eq!(sent.borrow().code, ["A", "B2"]);
    finish(
        &mut page,
        &mut env,
        "run2",
        json!({"status": "ok", "execution_count": 2}),
    );
    page.pump(&mut env);
    assert!(!page.has_queue());
}

#[test]
fn a_long_code_cell_collapses_to_its_first_line_and_keeps_its_output() {
    let mut page = page(
        &json!({
            "nbformat": 4,
            "metadata": {},
            "nbformat_minor": 5,
            "cells": [
                {"id": "x", "cell_type": "code",
                    "metadata": {"jupyter": {"outputs_hidden": false}, "tags": ["keep"]},
                    "source": "def f(a, b):\n    return a + b\nprint(f(1, 2))",
                    "outputs": [{"output_type": "stream", "name": "stdout", "text": ["3\n"]}],
                    "execution_count": 1},
                {"id": "y", "cell_type": "code", "metadata": {}, "source": "z = 1",
                    "outputs": [], "execution_count": null}
            ]
        })
        .to_string(),
    );
    let (mut env, rec) = env_with(json!({}));
    page.show(&mut env, 0, true, false, None).unwrap();
    assert!(page.menus["x"].1.contains(&"foldCode"));
    assert!(!page.menus["y"].1.contains(&"foldCode"));

    choose(&mut page, &mut env, "x", "foldCode", 1);
    page.show(&mut env, 0, true, false, None).unwrap();
    assert!(page.menus["x"].1.contains(&"unfoldCode"));
    let roots = rec.last_render();
    let cell = find(&roots, &page.name("x", "cell"))
        .expect("the cell")
        .to_string();
    assert!(!cell.contains("\"editable\":true"));
    assert!(cell.contains("def f(a, b):"));
    let output = find(&roots, &page.name("x", "out")).expect("the output row");
    assert!(output.to_string().contains('3'));

    // 收起状态写入与 JupyterLab 通用的单元格 metadata，其他字段保持不变。
    let folded_json = saved_json(&mut page);
    let metadata = &folded_json["cells"][0]["metadata"];
    assert_eq!(metadata["jupyter"]["source_hidden"], true);
    assert_eq!(metadata["jupyter"]["outputs_hidden"], false);
    assert_eq!(metadata["tags"], json!(["keep"]));

    // 重新打开笔记本时保持收起。
    let reopened_raw = saved_bytes(&mut page);
    let mut reopened = super::fixtures::page(std::str::from_utf8(&reopened_raw).unwrap());
    let (mut reopened_env, reopened_rec) = env_with(json!({}));
    reopened
        .show(&mut reopened_env, 0, true, false, None)
        .unwrap();
    assert!(reopened.menus["x"].1.contains(&"unfoldCode"));
    assert!(find(&reopened_rec.last_render(), &reopened.name("x", "src")).is_none());

    // 收起行的展开按钮会恢复编辑器，并清除收起标记。
    let unfold = json!(page.name("x", "unfoldCode"));
    page.event(&mut env, "winc/click", &json!({"id": unfold, "version": 2}));
    page.show(&mut env, 0, true, false, None).unwrap();
    assert!(page.menus["x"].1.contains(&"foldCode"));
    let roots = rec.last_render();
    let editor = find(&roots, &page.name("x", "src")).expect("the editor");
    assert_eq!(
        editor["text"],
        "def f(a, b):\n    return a + b\nprint(f(1, 2))"
    );
    let opened = saved_json(&mut page);
    let metadata = &opened["cells"][0]["metadata"];
    assert!(metadata["jupyter"].get("source_hidden").is_none());
    assert_eq!(metadata["jupyter"]["outputs_hidden"], false);
}

#[test]
fn a_folded_cell_runs_its_full_source_and_keeps_showing_the_output() {
    let mut page = page(
        &json!({
            "nbformat": 4,
            "metadata": {},
            "nbformat_minor": 5,
            "cells": [
                {"id": "x", "cell_type": "code", "metadata": {},
                    "source": "print(1)\nprint(2)", "outputs": [], "execution_count": null}
            ]
        })
        .to_string(),
    );
    let (mut env, rec) = env_with(json!({}));
    let sent = running(&mut page);
    page.show(&mut env, 0, true, false, None).unwrap();
    choose(&mut page, &mut env, "x", "foldCode", 1);
    let run = json!(page.name("x", "run"));
    page.event(&mut env, "winc/click", &json!({"id": run, "version": 2}));
    page.pump(&mut env);
    assert_eq!(sent.borrow().code, ["print(1)\nprint(2)"]);
    stream(&mut page, &mut env, "run1", "stdout", "3\n");
    finish(
        &mut page,
        &mut env,
        "run1",
        json!({"status": "ok", "execution_count": 1}),
    );
    page.pump(&mut env);
    page.show(&mut env, 0, true, false, None).unwrap();
    let roots = rec.last_render();
    assert!(find(&roots, &page.name("x", "src")).is_none());
    assert!(find(&roots, &page.name("x", "unfoldCode")).is_some());
    let output = find(&roots, &page.name("x", "out")).expect("the output row");
    assert!(output.to_string().contains('3'));
    assert!(page.menus["x"].1.contains(&"unfoldCode"));

    let unfold = json!(page.name("x", "unfoldCode"));
    page.event(&mut env, "winc/click", &json!({"id": unfold, "version": 3}));
    page.show(&mut env, 0, true, false, None).unwrap();
    let editor = find(&rec.last_render(), &page.name("x", "src"))
        .expect("the editor")
        .clone();
    assert_eq!(editor["text"], "print(1)\nprint(2)");
}

#[test]
fn undoing_a_deletion_restores_a_folded_cell_collapsed() {
    let mut page = page(
        &json!({
            "nbformat": 4,
            "metadata": {},
            "nbformat_minor": 5,
            "cells": [
                {"id": "x", "cell_type": "code", "metadata": {},
                    "source": "a = 1\nb = 2", "outputs": [], "execution_count": null},
                {"id": "y", "cell_type": "markdown", "metadata": {}, "source": "说明"}
            ]
        })
        .to_string(),
    );
    let (mut env, rec) = env_with(json!({}));
    page.show(&mut env, 0, true, false, None).unwrap();
    choose(&mut page, &mut env, "x", "foldCode", 1);
    choose(&mut page, &mut env, "x", "delete", 2);
    assert!(page.book().cell("x").is_none());
    page.event(&mut env, "winc/click", &json!({"id": "undo", "version": 3}));
    page.show(&mut env, 0, true, false, None).unwrap();
    let roots = rec.last_render();
    assert!(find(&roots, &page.name("x", "src")).is_none());
    assert!(find(&roots, &page.name("x", "unfoldCode")).is_some());
    assert!(page.menus["x"].1.contains(&"unfoldCode"));
    let saved = saved_json(&mut page);
    assert_eq!(
        saved["cells"][0]["metadata"]["jupyter"]["source_hidden"],
        true
    );
}

#[test]
fn changing_a_folded_cells_type_clears_the_folded_flag() {
    let mut page = page(
        &json!({
            "nbformat": 4,
            "metadata": {},
            "nbformat_minor": 5,
            "cells": [
                {"id": "x", "cell_type": "code", "metadata": {},
                    "source": "a = 1\nb = 2", "outputs": [], "execution_count": null}
            ]
        })
        .to_string(),
    );
    let (mut env, rec) = env_with(json!({}));
    page.show(&mut env, 0, true, false, None).unwrap();
    choose(&mut page, &mut env, "x", "foldCode", 1);
    choose(&mut page, &mut env, "x", "toRaw", 2);
    assert_eq!(page.book().cell("x").unwrap().kind, "raw");
    page.show(&mut env, 0, true, false, None).unwrap();
    assert!(!page.menus["x"].1.contains(&"foldCode"));
    assert!(!page.menus["x"].1.contains(&"unfoldCode"));
    let roots = rec.last_render();
    let editor = find(&roots, &page.name("x", "src")).expect("the editor");
    assert_eq!(editor["text"], "a = 1\nb = 2");
    let saved = saved_json(&mut page);
    assert_eq!(saved["cells"][0]["cell_type"], "raw");
    assert_eq!(saved["cells"][0]["metadata"], json!({}));
}

#[test]
fn folding_writes_jupyter_metadata_and_unfolding_leaves_the_file_unchanged() {
    let raw = json!({
        "cells": [{
            "cell_type": "code", "execution_count": null, "id": "x",
            "metadata": {"tags": ["t"]}, "outputs": [],
            "source": ["a = 1\n", "b = 2"]
        }],
        "metadata": {}, "nbformat": 4, "nbformat_minor": 5
    })
    .to_string();
    let mut page = page(&raw);
    let (mut env, _) = env_with(json!({}));
    page.show(&mut env, 0, true, false, None).unwrap();
    choose(&mut page, &mut env, "x", "foldCode", 1);
    let folded = saved_json(&mut page);
    assert_eq!(
        folded["cells"][0]["metadata"]["jupyter"]["source_hidden"],
        true
    );
    assert_eq!(folded["cells"][0]["metadata"]["tags"], json!(["t"]));

    let unfold = json!(page.name("x", "unfoldCode"));
    page.event(&mut env, "winc/click", &json!({"id": unfold, "version": 2}));
    assert_eq!(saved_bytes(&mut page), raw.as_bytes());
}

#[test]
fn a_single_line_cell_saved_as_folded_opens_collapsed_and_expands() {
    let raw = json!({
        "nbformat": 4,
        "nbformat_minor": 5,
        "metadata": {},
        "cells": [
            {"id": "x", "cell_type": "code",
                "metadata": {"jupyter": {"source_hidden": true}},
                "source": "x = 1", "outputs": [], "execution_count": null},
            {"id": "y", "cell_type": "markdown", "metadata": {}, "source": "说明"}
        ]
    })
    .to_string();
    let mut page = page(&raw);
    let (mut env, rec) = env_with(json!({}));
    page.show(&mut env, 0, true, false, None).unwrap();
    assert!(page.menus["x"].1.contains(&"unfoldCode"));
    assert!(!page.menus["x"].1.contains(&"foldCode"));
    let roots = rec.last_render();
    assert!(find(&roots, &page.name("x", "src")).is_none());
    let cell = find(&roots, &page.name("x", "cell"))
        .expect("the cell")
        .to_string();
    assert!(cell.contains("x = 1"));

    let unfold = json!(page.name("x", "unfoldCode"));
    page.event(&mut env, "winc/click", &json!({"id": unfold, "version": 1}));
    page.show(&mut env, 0, true, false, None).unwrap();
    let roots = rec.last_render();
    let editor = find(&roots, &page.name("x", "src")).expect("the editor");
    assert_eq!(editor["text"], "x = 1");
    // 单行代码不再显示收起选项；展开后空的 jupyter 对象也被移除。
    assert!(!page.menus["x"].1.contains(&"foldCode"));
    assert!(!page.menus["x"].1.contains(&"unfoldCode"));
    let saved = saved_json(&mut page);
    assert_eq!(saved["cells"][0]["metadata"], json!({}));
}

#[test]
fn a_cancelled_queue_keeps_waiting_outputs_and_execution_counts() {
    for action in ["interrupt", "restart"] {
        let mut page = page(RAW);
        let (mut env, _) = env();
        let first = page.book_mut().insert_cell(0, "code", "运行中").unwrap();
        let sent = running(&mut page);
        page.show(&mut env, 0, true, false, None).unwrap();
        page.run(
            &mut env,
            &[(first.clone(), "运行中".to_owned())],
            false,
            false,
        );
        page.pump(&mut env);
        page.run(
            &mut env,
            &[("x".to_owned(), "初始值".to_owned())],
            false,
            false,
        );
        assert_eq!(page.prompt(page.book().cell("x").unwrap()), "*");
        page.command(&mut env, action);
        assert_eq!(page.prompt(page.book().cell("x").unwrap()), "1");
        page.pump(&mut env);
        if action == "restart" {
            let serial = page.kernel_serial;
            page.kernel_event(&mut env, serial, KernelEvent::Ready);
        } else {
            finish(
                &mut page,
                &mut env,
                "run1",
                json!({"status": "error", "ename": "KeyboardInterrupt"}),
            );
        }
        page.pump(&mut env);
        assert_eq!(sent.borrow().code, ["运行中"]);
        let saved = saved_json(&mut page);
        assert_eq!(
            saved["cells"][1],
            serde_json::from_str::<Value>(RAW).unwrap()["cells"][0]
        );
        assert!(!page.has_queue());
        assert_eq!(sent.borrow().interrupts, usize::from(action == "interrupt"));
        assert_eq!(sent.borrow().restarts, usize::from(action == "restart"));
    }
}

#[test]
fn a_menu_target_survives_a_move_and_an_old_index_is_rejected() {
    let mut page = page(RAW);
    let (mut env, _) = env_with(json!({}));
    page.show(&mut env, 0, true, false, None).unwrap();
    let (old, options) = page.menus["x"].clone();
    choose(&mut page, &mut env, "x", "down", 1);
    let delete = options.iter().position(|o| *o == "delete").unwrap();
    page.event(
        &mut env,
        "winc/change",
        &json!({"id": old["id"], "value": delete, "version": 2}),
    );
    choose(&mut page, &mut env, "x", "before", 3);
    let saved = saved_json(&mut page);
    let sources: Vec<Value> = saved["cells"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["source"].clone())
        .collect();
    assert_eq!(sources, [json!(["标题"]), json!([]), json!("初始值")]);
    assert_eq!(
        saved["cells"][2]["outputs"],
        serde_json::from_str::<Value>(RAW).unwrap()["cells"][0]["outputs"]
    );
}

#[test]
fn an_edit_during_a_run_keeps_both_versions_of_the_work() {
    let mut page = page(RAW);
    let (mut env, _) = env_with(json!({}));
    let sent = running(&mut page);
    page.show(&mut env, 0, true, false, None).unwrap();
    page.run(
        &mut env,
        &[("x".to_owned(), "初始值".to_owned())],
        false,
        false,
    );
    page.pump(&mut env);
    assert_eq!(sent.borrow().code, ["初始值"]);
    let editor = page.name("x", "src");
    page.event(
        &mut env,
        "winc/input",
        &json!({"id": editor, "version": 1, "value": "print(99)"}),
    );
    stream(&mut page, &mut env, "run1", "stdout", "2\n");
    finish(
        &mut page,
        &mut env,
        "run1",
        json!({"status": "ok", "execution_count": 2}),
    );
    page.pump(&mut env);
    let saved = saved_json(&mut page);
    assert_eq!(saved["cells"][0]["source"], "print(99)");
    assert_eq!(saved["cells"][0]["outputs"][0]["text"], json!(["2\n"]));
    let output = page.output(&mut env, "x");
    assert_eq!(
        output["children"][0]["hotspots"][0]["tooltip"],
        tr("oldOutput")
    );
}

#[test]
fn undoing_a_deletion_keeps_outputs_and_the_edit_in_between() {
    let mut page = page(RAW);
    let (mut env, rec) = env_with(json!({}));
    page.show(&mut env, 0, true, false, None).unwrap();
    choose(&mut page, &mut env, "x", "delete", 1);
    assert!(find(&rec.last_render(), "undo").is_some());
    page.book_mut().set_source("y", "修改");
    page.event(&mut env, "winc/click", &json!({"id": "undo", "version": 2}));
    assert_eq!(page.selected.as_deref(), Some("x"));
    let restored = saved_bytes(&mut page);
    let expected = RAW.replace("标题", "修改");
    assert_eq!(String::from_utf8(restored).unwrap(), expected);
}

#[test]
fn a_lossy_conversion_needs_the_current_confirmation() {
    let mut page = page(RAW);
    let (mut env, _) = env_with(json!({}));
    page.show(&mut env, 0, true, false, None).unwrap();
    choose(&mut page, &mut env, "x", "toMarkdown", 1);
    let confirm = |page: &Page| {
        page.actions
            .iter()
            .find(|(_, v)| **v == ("confirm".to_owned(), "x".to_owned()))
            .map(|(k, _)| k.clone())
            .unwrap()
    };
    let old = confirm(&page);
    choose(&mut page, &mut env, "x", "toRaw", 2);
    page.event(&mut env, "winc/click", &json!({"id": old, "version": 3}));
    assert_eq!(saved_bytes(&mut page), RAW.as_bytes());
    let card = page.cell(&mut env, "x", 0);
    let ids: Vec<&str> = card["children"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|n| n["id"].as_str())
        .collect();
    assert!(ids.contains(&page.name("x", "out").as_str()));
    let current = confirm(&page);
    page.event(
        &mut env,
        "winc/click",
        &json!({"id": current, "version": 4}),
    );
    assert_eq!(page.book().cell("x").unwrap().kind, "raw");
    assert!(page.book().cell("x").unwrap().outputs.is_empty());
}

#[test]
fn a_password_is_transient_and_a_late_submit_cannot_answer_the_next_prompt() {
    let mut page = page(RAW);
    let (mut env, rec) = env_with(json!({}));
    let sent = running(&mut page);
    page.show(&mut env, 0, true, false, None).unwrap();
    page.session.bind("x", "run");
    let serial = page.kernel_serial;
    let ask = |prompt: &str, password: bool| {
        KernelEvent::Stdin(Msg::new(
            "input_request",
            json!({"prompt": prompt, "password": password}),
            None,
        ))
    };
    page.kernel_event(&mut env, serial, ask("密码？", true));
    let name = page.question.as_ref().unwrap().name.clone();
    page.event(
        &mut env,
        "winc/input",
        &json!({"id": name, "value": "private-answer"}),
    );
    page.event(
        &mut env,
        "winc/click",
        &json!({"id": format!("{name}.send")}),
    );
    assert_eq!(sent.borrow().input_replies, ["private-answer"]);
    assert!(page.output(&mut env, "x").to_string().contains("密码？"));
    page.kernel_event(&mut env, serial, ask("", false));
    page.event(
        &mut env,
        "winc/submit",
        &json!({"id": name, "value": "private-answer"}),
    );
    assert_eq!(sent.borrow().input_replies.len(), 1);
    page.close(&mut env);
    let text = serde_json::to_string(&*rec.sent.borrow()).unwrap();
    assert!(!text.contains("private-answer"));
    assert_eq!(saved_bytes(&mut page), RAW.as_bytes());
}

#[test]
fn an_echoed_input_stays_in_the_running_cell_and_out_of_the_saved_stream() {
    let mut page = page(RAW);
    let (mut env, _) = env_with(json!({}));
    let _sent = running(&mut page);
    let other = page.book_mut().insert_cell(0, "code", "").unwrap();
    page.show(&mut env, 0, true, false, None).unwrap();
    let collector = page.session.bind("x", "run");
    stream(&mut page, &mut env, "run", "stdout", "开始\n");
    let serial = page.kernel_serial;
    let ask = Msg::new(
        "input_request",
        json!({"prompt": "你的名字？", "password": false}),
        None,
    );
    page.kernel_event(&mut env, serial, KernelEvent::Stdin(ask));
    let output = page.output(&mut env, "x");
    let prompt = find(std::slice::from_ref(&output), "stdin")
        .unwrap()
        .clone();
    assert!(!page.output(&mut env, &other).to_string().contains("stdin"));
    let field = prompt["children"][1]["children"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    page.event(
        &mut env,
        "winc/submit",
        &json!({"id": field, "value": "小明"}),
    );
    stream(&mut page, &mut env, "run", "stdout", "结束\n");
    page.session.running.remove("x");
    {
        let Page { session, doc, .. } = &mut page;
        session.commit(&mut doc.book, "x", collector);
    }
    let rendered = page.output(&mut env, "x").to_string();
    let at = |needle: &str| rendered.find(needle).unwrap_or(usize::MAX);
    assert!(at("开始") < at("你的名字？小明") && at("你的名字？小明") < at("结束"));
    let saved = saved_json(&mut page);
    assert_eq!(
        saved["cells"][1]["outputs"],
        json!([{"output_type": "stream", "name": "stdout", "text": ["开始\n", "结束\n"]}])
    );
}

#[test]
fn crlf_in_a_source_round_trips_through_the_editor_and_a_save() {
    let raw = RAW.replacen("初始值", "one\\r\\ntwo", 1);
    let mut page = page(&raw);
    let (mut env, rec) = env_with(json!({}));
    page.show(&mut env, 0, true, false, None).unwrap();
    let roots = rec.last_render();
    let editor = find(&roots, &page.name("x", "src")).unwrap().clone();
    assert_eq!(editor["text"], "one\ntwo");
    page.event(
        &mut env,
        "winc/input",
        &json!({"id": editor["id"], "value": editor["text"], "version": 1}),
    );
    assert_eq!(saved_bytes(&mut page), raw.as_bytes());
    page.event(
        &mut env,
        "winc/input",
        &json!({"id": editor["id"], "value": "one\nthree", "version": 2}),
    );
    assert_eq!(
        saved_bytes(&mut page),
        raw.replace("two", "three").as_bytes()
    );
}

#[test]
fn splices_and_reorders_keep_unknown_fields() {
    let mut doc = crate::document::Document::new(RAW.as_bytes().to_vec()).unwrap();
    assert_eq!(doc.snapshot().unwrap().to_vec(), RAW.as_bytes());
    doc.book.set_source("x", "中文🙂");
    let updated = RAW.replacen("初始值", "中文🙂", 1);
    let snapshot = doc.snapshot().unwrap();
    let mut cursor = crate::document::Cursor::default();
    let mut joined = Vec::new();
    while let Some(chunk) = snapshot.next_chunk(&mut cursor, 7) {
        assert!(chunk.len() <= 7);
        joined.extend(chunk);
    }
    assert_eq!(joined, updated.as_bytes());
    doc.book.move_cell("x", 1).unwrap();
    let moved = doc.snapshot().unwrap().to_vec();
    let mut expected: Value = serde_json::from_str(&updated).unwrap();
    expected["cells"].as_array_mut().unwrap().reverse();
    assert_eq!(serde_json::from_slice::<Value>(&moved).unwrap(), expected);
    assert!(String::from_utf8(moved).unwrap().contains("1.000e+02"));
}

#[test]
fn a_late_display_update_cannot_restore_cleared_output() {
    let mut page = page(RAW);
    let (mut env, _) = env_with(json!({}));
    let _sent = running(&mut page);
    let collector = page.session.bind("x", "run");
    let serial = page.kernel_serial;
    let msg = {
        let mut msg = Msg::new(
            "display_data",
            json!({"transient": {"display_id": "chart"}, "data": {"text/plain": "A"}}),
            Some("run"),
        );
        msg.metadata = Value::Null;
        msg
    };
    page.kernel_event(&mut env, serial, KernelEvent::Iopub(msg.clone()));
    page.session.running.remove("x");
    {
        let Page { session, doc, .. } = &mut page;
        session.commit(&mut doc.book, "x", collector);
    }
    page.show(&mut env, 0, true, false, None).unwrap();
    choose(&mut page, &mut env, "x", "clear", 1);
    let update = Msg {
        msg_type: "update_display_data".to_owned(),
        ..msg.clone()
    };
    page.kernel_event(&mut env, serial, KernelEvent::Iopub(update));
    page.kernel_event(&mut env, serial, KernelEvent::Iopub(msg));
    {
        let Page { session, doc, .. } = &mut page;
        assert!(session.outputs(&doc.book, "x").is_empty());
    }
    assert_eq!(saved_json(&mut page)["cells"][0]["outputs"], json!([]));
}

fn saving_server() -> (Server, std::rc::Rc<Recorder>) {
    let mut page = page(RAW);
    let (mut env, rec) = env_with(json!({"revision": 11, "limits": {"chunkBytes": 64}}));
    page.show(&mut env, 0, true, false, None).unwrap();
    let mut server = Server::new(env);
    server.pages.insert(4, page);
    (server, rec)
}

#[test]
fn a_save_in_flight_and_a_failed_follow_up_keep_later_edits() {
    let (mut server, rec) = saving_server();
    {
        let page = server.pages.get_mut(&4).unwrap();
        page.book_mut().set_source("x", "第一次修改");
        page.acknowledge(&server.env, Some(1));
    }
    let remote = json!({"host": "lab", "path": "/book.ipynb"});
    server.handle(request(
        6,
        "winc/save",
        json!({"page": "notebook", "tab": 4, "path": null, "remote": remote, "version": 1, "saveToken": "a:1"}),
    ));
    let mut data: Vec<u8> = Vec::new();
    let mut answered = 0;
    loop {
        let requests = rec.requests.borrow().clone();
        if requests.len() <= answered {
            break;
        }
        let (id, method, params) = requests[answered].clone();
        answered += 1;
        assert_eq!(method, "winc/writeFile");
        assert_eq!(params["remote"], remote);
        assert_eq!(params["saveToken"], "a:1");
        assert_eq!(params["offset"], data.len());
        if data.is_empty() {
            let page = server.pages.get_mut(&4).unwrap();
            page.book_mut().set_source("x", "第二次修改");
            page.acknowledge(&server.env, Some(2));
        }
        data.extend(winc_plugin::wire::decode(params["base64"].as_str().unwrap()).unwrap());
        let done = data.len() as u64 == params["length"].as_u64().unwrap();
        server.handle(Event::Reply(id, Ok(json!({"written": done}))));
    }
    let saved: Value = serde_json::from_slice(&data).unwrap();
    assert_eq!(saved["cells"][0]["source"], "第一次修改");
    let page = &server.pages[&4];
    assert_eq!(page.location, local());
    assert!(page.book().dirty());
    assert_eq!(
        rec.responses.borrow().last().unwrap().1,
        json!({"result": true})
    );

    server.handle(request(
        7,
        "winc/save",
        json!({"page": "notebook", "tab": 4, "path": "/book.ipynb", "remote": null, "version": 2, "saveToken": "a:2"}),
    ));
    let (id, _, _) = rec.requests.borrow().last().unwrap().clone();
    let Event::Reply(_, reply) = error_reply(-32011) else {
        unreachable!("an error reply")
    };
    server.handle(Event::Reply(id, reply));
    let response = rec.responses.borrow().last().unwrap().1.clone();
    assert_eq!(response["error"]["code"], -32011);
    let page = &server.pages[&4];
    assert_eq!(page.book().cell("x").unwrap().source, "第二次修改");
    assert!(page.book().dirty());
    assert_eq!(page.doc.saved.to_vec(), RAW.as_bytes());
    assert!(!page.saving);
}

#[test]
fn a_file_over_the_limit_never_opens_and_never_saves_a_valid_prefix() {
    let capabilities = json!({"revision": 11, "hostRequests": ["winc/save", "winc/revert"],
        "fields": {"winc/save": ["saveToken"], "winc/writeFile": ["saveToken"], "winc/readFile": ["tab"]},
        "nodeProperties": {"code": ["editable"]}});
    let (env, rec) = env_with(capabilities);
    let mut server = Server::new(env);
    server.handle(notification(
        "winc/pageOpened",
        json!({"page": "notebook", "tab": 4, "path": "/book.ipynb", "remote": null}),
    ));
    let (id, method, params) = rec.requests.borrow()[0].clone();
    assert_eq!(
        (method.as_str(), params["offset"].clone()),
        ("winc/readFile", json!(0))
    );
    let data = winc_plugin::wire::encode(RAW.as_bytes());
    server.handle(Event::Reply(
        id,
        Ok(json!({"length": (16 << 20) + 1, "base64": data})),
    ));
    assert!(!server.pages.contains_key(&4));
    server.handle(request(
        9,
        "winc/save",
        json!({"page": "notebook", "tab": 4, "path": "/book.ipynb", "remote": null, "version": 0, "saveToken": "a:2"}),
    ));
    assert!(
        rec.responses
            .borrow()
            .last()
            .unwrap()
            .1
            .get("error")
            .is_some()
    );
    assert_eq!(rec.requests.borrow().len(), 1);
    let render = rec
        .sent
        .borrow()
        .iter()
        .rev()
        .find(|m| m["method"] == "winc/render")
        .cloned()
        .unwrap();
    assert!(
        render["params"]["nodes"][0]["text"]
            .as_str()
            .unwrap()
            .contains("16")
    );
}

#[test]
fn a_variable_probe_cannot_finish_a_cell_or_split_run_all() {
    let (mut env, rec) = env();
    let mut page = page(RAW);
    page.book_mut().insert_cell(2, "code", "下一格").unwrap();
    let sent = running(&mut page);
    page.show(&mut env, 0, true, false, None).unwrap();
    let mut server = Server::new(env);
    server.pages.insert(4, page);
    server.handle(notification(
        "winc/activeEditorChanged",
        json!({"plugin":"winc.ipynb","page":"notebook","tab":4}),
    ));
    assert!(sent.borrow().code.is_empty());
    server.handle(notification(
        "winc/pageOpened",
        json!({"page":"variables","tab":7,"width":260}),
    ));
    let status = |id, state: &str| Event::Kernel {
        tab: 4,
        serial: 0,
        event: KernelEvent::Iopub(Msg::new(
            "status",
            json!({"execution_state":state}),
            Some(id),
        )),
    };
    let reply = |id, count| Event::Kernel {
        tab: 4,
        serial: 0,
        event: KernelEvent::Shell(Msg::new(
            "execute_reply",
            json!({"status":"ok","execution_count":count}),
            Some(id),
        )),
    };
    server.handle(status("run1", "busy"));
    assert_eq!(server.pages[&4].state, "idle");
    server.handle(notification(
        "winc/action",
        json!({"action":"run-all","context":{"tab":4,"page":"notebook"}}),
    ));
    server.handle(status("run1", "idle"));
    server.handle(reply("run1", 99));
    server.handle(reply("run2", 1));
    assert_eq!(sent.borrow().code, ["", "初始值"]);
    assert!(server.pages[&4].session.running.contains("x"));
    server.handle(status("run2", "idle"));
    assert_eq!(sent.borrow().code, ["", "初始值", "下一格"]);
    server.handle(status("run3", "idle"));
    server.handle(reply("run3", 2));
    assert_eq!(sent.borrow().code, ["", "初始值", "下一格", ""]);
    server.handle(Event::Kernel {
        tab: 4,
        serial: 0,
        event: KernelEvent::Shell(Msg::new(
            "execute_reply",
            json!({
                "status":"ok", "user_expressions":{"variables":{"status":"ok","data":{
                    "text/plain": r#"'{"total":1,"rows":[{"name":"x","detail":"int · 2"}]}'"#
                }}}
            }),
            Some("run4"),
        )),
    });
    server.handle(status("run4", "idle"));
    let nodes = rec.last_render();
    let tree = find(&nodes, "variables").unwrap();
    assert_eq!(tree["type"], "tree");
    assert_eq!(tree["items"][0]["text"], "x");
    assert_eq!(tree["items"][0]["detail"], "int · 2");
    let page = &server.pages[&4];
    assert_eq!(page.prompt(page.book().cell("x").unwrap()), "1");
}
