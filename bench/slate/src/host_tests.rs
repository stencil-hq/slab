use slab_kernel::{
	dispatch::{self, Event, RangeEdit, RangeEndpoint},
	frame::{self as kframe, FieldRun, FieldRuns},
};
use slab_native::view::ShellHost;

use super::*;
use crate::model::Page;

fn event(etype: u32, key: &str, text: &str) -> Event {
	Event {
		etype,
		x: 0.0,
		y: 0.0,
		dx: 0.0,
		dy: 0.0,
		button: 0,
		clicks: 0,
		key: key.into(),
		text: text.into(),
		clauses: Vec::new(),
		mods: 0,
	}
}

fn block(key: &str, kind: Kind, text: &str, runs: &[(u32, i32, i32)]) -> Block {
	Block {
		key: key.into(),
		kind,
		checked: false,
		text: text.into(),
		runs: FieldRuns {
			revision: 7,
			runs:     runs
				.iter()
				.map(|&(style, start, end)| FieldRun { style, start, end })
				.collect(),
		},
	}
}

fn harness(blocks: Vec<Block>) -> (NativeDocument, SlateHost) {
	let mut document = compile_document().expect("editor document compiles");
	let model = Doc {
		pages:        vec![Page { key: "p1".into(), title: "Test".into(), blocks }],
		active:       0,
		next_id:      100,
		sidebar_open: true,
	};
	let mut host = SlateHost::new(model);
	kframe::inst_set_env(&mut document.inst, 900.0, 640.0, 0, false, false);
	host.initialize(&mut document.inst);
	kframe::inst_frame(&mut document.inst, 0.0);
	let keys: Vec<_> = host
		.model
		.active_page()
		.blocks
		.iter()
		.map(|block| block.key.clone())
		.collect();
	assert!(host.bind_fields(&mut document.inst, &keys));
	kframe::inst_frame(&mut document.inst, 1.0);
	(document, host)
}

#[test]
fn canonical_locator_and_split_preserve_runs() {
	let (mut document, mut host) = harness(vec![
		block("title", Kind::Title, "Test", &[]),
		block("body", Kind::Paragraph, "abcdef", &[(0, 1, 5), (4, 2, 4)]),
	]);
	let locator = SlateHost::locator("body");
	assert_eq!(locator, "#blocks-list~body/key/col@1/row@1/text@0");
	assert_eq!(kframe::inst_field_text(&document.inst, &locator).as_deref(), Some("abcdef"));
	assert!(kframe::inst_set_caret(&mut document.inst, &locator, 3, 3));
	let effects =
		kframe::inst_dispatch(&mut document.inst, &event(dispatch::E_KEY_DOWN, "Enter", ""));
	assert_eq!(effects.sig_item, ["body"]);
	host.effects(&mut document, &effects);
	let blocks = &host.model.active_page().blocks;
	assert_eq!((&blocks[1].text, &blocks[2].text), (&"abc".to_string(), &"def".to_string()));
	assert_eq!(blocks[1].runs.runs, vec![FieldRun { style: 0, start: 1, end: 3 }, FieldRun {
		style: 4,
		start: 2,
		end:   3,
	}]);
	assert_eq!(blocks[2].runs.runs, vec![FieldRun { style: 0, start: 0, end: 2 }, FieldRun {
		style: 4,
		start: 0,
		end:   1,
	}]);
	let new_locator = SlateHost::locator(&blocks[2].key);
	assert_eq!(
		kframe::inst_get_caret(&document.inst, &new_locator).map(|caret| caret.caret),
		Some(0)
	);
}

#[test]
fn merge_up_offsets_runs_and_places_caret_at_junction() {
	let (mut document, mut host) = harness(vec![
		block("title", Kind::Title, "Test", &[]),
		block("a", Kind::Paragraph, "abc", &[(0, 0, 2)]),
		block("b", Kind::Paragraph, "de", &[(4, 0, 2)]),
	]);
	assert!(kframe::inst_set_caret(&mut document.inst, &SlateHost::locator("b"), 0, 0));
	assert!(host.merge_up(&mut document.inst, "b"));
	let merged = &host.model.active_page().blocks[1];
	assert_eq!(merged.text, "abcde");
	assert_eq!(merged.runs.runs, vec![FieldRun { style: 0, start: 0, end: 2 }, FieldRun {
		style: 4,
		start: 3,
		end:   5,
	}]);
	assert_eq!(
		kframe::inst_get_caret(&document.inst, &SlateHost::locator("a")).map(|caret| caret.caret),
		Some(3)
	);
}

#[test]
fn nav_down_retains_visual_goal_across_different_width_text() {
	let (mut document, mut host) = harness(vec![
		block("title", Kind::Title, "Test", &[]),
		block("wide", Kind::Paragraph, "WWWWWWWWWW", &[]),
		block("narrow", Kind::Paragraph, "iiii", &[]),
	]);
	assert!(kframe::inst_set_caret_goal(
		&mut document.inst,
		&SlateHost::locator("wide"),
		5,
		5,
		72.0
	));
	assert!(host.navigate(&mut document.inst, "wide", "nav_down"));
	let caret = kframe::inst_get_caret(&document.inst, &SlateHost::locator("narrow"))
		.expect("destination caret");
	assert_eq!(caret.goal_x, 72.0);
}

#[test]
fn dispatched_change_autoformats_markdown_prefix() {
	let (mut document, mut host) = harness(vec![
		block("title", Kind::Title, "Test", &[]),
		block("body", Kind::Paragraph, "", &[]),
	]);
	assert!(kframe::inst_set_caret(&mut document.inst, &SlateHost::locator("body"), 0, 0));
	let effects = kframe::inst_dispatch(&mut document.inst, &event(dispatch::E_TEXT, "", "# "));
	assert!(!effects.sig_runs.is_empty(), "typing emits a rich change payload");
	host.effects(&mut document, &effects);
	let body = &host.model.active_page().blocks[1];
	assert_eq!(body.kind, Kind::H1);
	assert_eq!(body.text, "");
	assert_eq!(
		kframe::inst_get_caret(&document.inst, &SlateHost::locator("body")).map(|caret| caret.caret),
		Some(0)
	);
}

#[test]
fn undo_and_redo_split_restore_content_runs_and_carets() {
	let original_runs = vec![(0, 1, 5), (4, 2, 4)];
	let (mut document, mut host) = harness(vec![
		block("title", Kind::Title, "Test", &[]),
		block("body", Kind::Paragraph, "abcdef", &original_runs),
	]);
	assert!(kframe::inst_set_caret(&mut document.inst, &SlateHost::locator("body"), 3, 3));
	assert!(host.split(&mut document.inst, "body"));
	let new_key = host.model.active_page().blocks[2].key.clone();
	assert!(host.undo(&mut document.inst));
	assert_eq!(host.model.active_page().blocks.len(), 2);
	let restored = &host.model.active_page().blocks[1];
	assert_eq!(restored.text, "abcdef");
	assert_eq!(restored.runs.runs, block("x", Kind::Paragraph, "", &original_runs).runs.runs);
	assert_eq!(
		kframe::inst_get_caret(&document.inst, &SlateHost::locator("body")).map(|caret| caret.caret),
		Some(3)
	);
	assert!(host.redo(&mut document.inst));
	assert_eq!(host.model.active_page().blocks.len(), 3);
	assert_eq!(
		kframe::inst_get_caret(&document.inst, &SlateHost::locator(&new_key))
			.map(|caret| caret.caret),
		Some(0)
	);
}

#[test]
fn toggle_checked_updates_model_and_is_undoable() {
	let (mut document, mut host) = harness(vec![
		block("title", Kind::Title, "Test", &[]),
		block("todo", Kind::Todo, "ship", &[]),
	]);
	assert!(host.toggle_checked(&mut document.inst, "todo"));
	assert!(host.model.active_page().blocks[1].checked);
	assert_eq!(kframe::inst_list_len(&document.inst, BLOCKS_PARAM, ""), 2);
	assert!(host.undo(&mut document.inst));
	assert!(!host.model.active_page().blocks[1].checked);
}

#[test]
fn numbered_labels_recompute_after_insert_and_remove() {
	let (mut document, mut host) = harness(vec![
		block("title", Kind::Title, "Test", &[]),
		block("one", Kind::Numbered, "one", &[]),
		block("two", Kind::Numbered, "two", &[]),
	]);
	assert_eq!(numbered_labels(&host.model.active_page().blocks), ["", "1.", "2."]);
	assert!(kframe::inst_set_caret(&mut document.inst, &SlateHost::locator("one"), 3, 3));
	assert!(host.split(&mut document.inst, "one"));
	assert_eq!(numbered_labels(&host.model.active_page().blocks), ["", "1.", "2.", "3."]);
	let inserted = host.model.active_page().blocks[2].key.clone();
	assert!(host.merge_up(&mut document.inst, &inserted));
	assert_eq!(numbered_labels(&host.model.active_page().blocks), ["", "1.", "2."]);
}

#[test]
fn slash_filter_pick_is_one_undoable_turn_into() {
	let (mut document, mut host) = harness(vec![
		block("title", Kind::Title, "Test", &[]),
		block("body", Kind::Paragraph, "", &[]),
	]);
	assert!(kframe::inst_set_caret(&mut document.inst, &SlateHost::locator("body"), 0, 0));
	let effects =
		kframe::inst_dispatch(&mut document.inst, &event(dispatch::E_TEXT, "", "/heading 1"));
	host.effects(&mut document, &effects);
	assert!(host.menus.slash_open);
	assert_eq!(
		host
			.menus
			.slash_items
			.iter()
			.map(|item| item.key)
			.collect::<Vec<_>>(),
		["h1"]
	);
	assert!(host.slash_pick(&mut document.inst, "h1"));
	let body = &host.model.active_page().blocks[1];
	assert_eq!((body.kind, body.text.as_str()), (Kind::H1, ""));
	assert!(host.undo(&mut document.inst));
	assert_eq!(
		(host.model.active_page().blocks[1].kind, host.model.active_page().blocks[1].text.as_str()),
		(Kind::Paragraph, "/heading 1")
	);
}

#[test]
fn context_delete_and_undo_restore_runs() {
	let expected = block("body", Kind::Paragraph, "styled", &[(0, 0, 3), (4, 3, 6)]);
	let (mut document, mut host) =
		harness(vec![block("title", Kind::Title, "Test", &[]), expected.clone()]);
	assert!(host.open_context(&mut document.inst, "body"));
	assert!(host.delete_block(&mut document.inst, "body"));
	assert_eq!(host.model.active_page().blocks.len(), 1);
	assert!(host.undo(&mut document.inst));
	assert_eq!(host.model.active_page().blocks[1], expected);
}

#[test]
fn cross_block_copy_markdown_and_cut_are_single_transaction() {
	let (mut document, mut host) = harness(vec![
		block("a", Kind::H1, "Alpha", &[]),
		block("b", Kind::Bullet, "Beta", &[(0, 0, 4)]),
		block("c", Kind::Quote, "Gamma", &[]),
	]);
	let range = RangeEdit {
		kind:   dispatch::RANGE_EDIT_COPY,
		anchor: RangeEndpoint { key: SlateHost::locator("a"), offset: 2 },
		head:   RangeEndpoint { key: SlateHost::locator("c"), offset: 2 },
		text:   String::new(),
	};
	assert!(host.range_clipboard(&mut document.inst, &range));
	assert_eq!(host.clipboard_text().as_deref(), Some("# pha\n- Beta\n> Ga\n"));
	let mut cut = range;
	cut.kind = dispatch::RANGE_EDIT_CUT;
	assert!(host.range_clipboard(&mut document.inst, &cut));
	assert_eq!(host.model.active_page().blocks.len(), 1);
	assert_eq!(host.model.active_page().blocks[0].text, "Almma");
	assert!(host.undo(&mut document.inst));
	assert_eq!(
		host
			.model
			.active_page()
			.blocks
			.iter()
			.map(|block| block.text.as_str())
			.collect::<Vec<_>>(),
		["Alpha", "Beta", "Gamma"]
	);
}

#[test]
fn multiline_markdown_paste_inserts_typed_blocks_below_focus() {
	let (mut document, mut host) = harness(vec![block("body", Kind::Paragraph, "before", &[])]);
	assert!(host.paste_text(
		&mut document.inst,
		"body",
		"# Heading\n- item\n- [x] done\n> quote\n```\nlet x = 1;\n```",
	));
	let blocks = &host.model.active_page().blocks;
	assert_eq!(blocks.iter().map(|block| block.kind).collect::<Vec<_>>(), [
		Kind::Paragraph,
		Kind::H1,
		Kind::Bullet,
		Kind::Todo,
		Kind::Quote,
		Kind::Code,
	]);
	assert!(blocks[3].checked);
	assert_eq!(blocks[5].text, "let x = 1;");
	assert!(host.undo(&mut document.inst));
	assert_eq!(host.model.active_page().blocks.len(), 1);
}

#[test]
fn drag_drop_reorders_once_and_recomputes_labels() {
	let (mut document, mut host) = harness(vec![
		block("a", Kind::Numbered, "one", &[]),
		block("b", Kind::Numbered, "two", &[]),
		block("c", Kind::Paragraph, "break", &[]),
	]);
	assert!(host.drag_drop(&mut document.inst, "c", "a"));
	assert_eq!(
		host
			.model
			.active_page()
			.blocks
			.iter()
			.map(|block| block.key.as_str())
			.collect::<Vec<_>>(),
		["c", "a", "b"]
	);
	assert_eq!(numbered_labels(&host.model.active_page().blocks), ["", "1.", "2."]);
	assert!(host.undo(&mut document.inst));
	assert_eq!(
		host
			.model
			.active_page()
			.blocks
			.iter()
			.map(|block| block.key.as_str())
			.collect::<Vec<_>>(),
		["a", "b", "c"]
	);
}

#[test]
fn persistence_round_trip_preserves_kinds_runs_keys_and_next_id() {
	let path =
		std::env::temp_dir().join(format!("slate-host-{}-roundtrip.json", std::process::id()));
	let model = Doc {
		pages:        vec![Page {
			key:    "p40".into(),
			title:  "Saved".into(),
			blocks: vec![
				block("b41", Kind::Title, "Saved", &[(0, 0, 5)]),
				block("b42", Kind::Code, "x", &[(1, 0, 1), (2, 0, 1), (3, 0, 1), (4, 0, 1)]),
			],
		}],
		active:       0,
		next_id:      43,
		sidebar_open: false,
	};
	crate::persist::save(&path, &model).expect("save");
	let loaded = crate::persist::load(&path).expect("load");
	std::fs::remove_file(path).expect("remove fixture");
	assert_eq!(loaded.pages[0].key, model.pages[0].key);
	assert_eq!(
		loaded.pages[0]
			.blocks
			.iter()
			.map(|block| (&block.key, block.kind, &block.runs.runs))
			.collect::<Vec<_>>(),
		model.pages[0]
			.blocks
			.iter()
			.map(|block| (&block.key, block.kind, &block.runs.runs))
			.collect::<Vec<_>>()
	);
	assert_eq!((loaded.active, loaded.sidebar_open), (model.active, model.sidebar_open));
	assert_eq!(loaded.next_id, 43);
}

#[test]
fn escape_closes_slash_without_changing_text() {
	let (mut document, mut host) = harness(vec![block("body", Kind::Paragraph, "/", &[])]);
	host
		.menus
		.open_slash("body", SlateHost::locator("body"), "", false);
	host.push_menus(&mut document.inst);
	assert!(kframe::inst_set_caret(&mut document.inst, &SlateHost::locator("body"), 1, 1));
	let effects =
		kframe::inst_dispatch(&mut document.inst, &event(dispatch::E_KEY_DOWN, "Escape", ""));
	host.effects(&mut document, &effects);
	assert!(!host.menus.slash_open);
	assert_eq!(host.model.active_page().blocks[0].text, "/");
}

#[test]
fn claimed_command_v_routes_raw_multiline_clipboard_to_host() {
	let (mut document, mut host) = harness(vec![block("body", Kind::Paragraph, "before", &[])]);
	host.set_clipboard_text("# Heading\n- item\n[ ] todo");
	assert!(kframe::inst_set_caret(&mut document.inst, &SlateHost::locator("body"), 6, 6));
	let mut command = event(dispatch::E_KEY_DOWN, "v", "");
	command.mods = dispatch::M_META;
	let effects = kframe::inst_dispatch(&mut document.inst, &command);
	host.effects(&mut document, &effects);
	assert_eq!(
		host
			.model
			.active_page()
			.blocks
			.iter()
			.map(|block| block.kind)
			.collect::<Vec<_>>(),
		[Kind::Paragraph, Kind::H1, Kind::Bullet, Kind::Todo],
	);
	assert_eq!(host.model.active_page().blocks[0].text, "before");
}

#[test]
fn claimed_command_c_writes_focused_selection() {
	let (mut document, mut host) = harness(vec![block("body", Kind::Paragraph, "abcdef", &[])]);
	assert!(kframe::inst_set_caret(&mut document.inst, &SlateHost::locator("body"), 4, 1));
	let mut command = event(dispatch::E_KEY_DOWN, "c", "");
	command.mods = dispatch::M_META;
	let effects = kframe::inst_dispatch(&mut document.inst, &command);
	host.effects(&mut document, &effects);
	assert_eq!(host.clipboard_text().as_deref(), Some("bcd"));
	assert_eq!(host.model.active_page().blocks[0].text, "abcdef");
}

#[test]
fn command_b_toggles_bold_over_selection() {
	let (mut document, mut host) = harness(vec![block("body", Kind::Paragraph, "abcdef", &[])]);
	assert!(kframe::inst_set_caret(&mut document.inst, &SlateHost::locator("body"), 4, 1));
	let mut command = event(dispatch::E_KEY_DOWN, "b", "");
	command.mods = dispatch::M_META;
	let effects = kframe::inst_dispatch(&mut document.inst, &command);
	host.effects(&mut document, &effects);
	let runs =
		kframe::inst_field_runs(&document.inst, &SlateHost::locator("body")).expect("field has runs");
	assert_eq!(runs.runs, vec![FieldRun { style: 0, start: 1, end: 4 }], "bold spans [1,4)");
	assert_eq!(host.model.active_page().blocks[0].text, "abcdef", "toggle changes no text");

	let mut command = event(dispatch::E_KEY_DOWN, "b", "");
	command.mods = dispatch::M_META;
	let effects = kframe::inst_dispatch(&mut document.inst, &command);
	host.effects(&mut document, &effects);
	let runs =
		kframe::inst_field_runs(&document.inst, &SlateHost::locator("body")).expect("field has runs");
	assert!(runs.runs.is_empty(), "second toggle removes the style");
}

#[test]
fn command_e_marks_code_and_command_i_marks_italic() {
	let (mut document, mut host) = harness(vec![block("body", Kind::Paragraph, "abcdef", &[])]);
	assert!(kframe::inst_set_caret(&mut document.inst, &SlateHost::locator("body"), 3, 0));
	for (key, style) in [("e", 4u32), ("i", 1u32)] {
		let mut command = event(dispatch::E_KEY_DOWN, key, "");
		command.mods = dispatch::M_META;
		let effects = kframe::inst_dispatch(&mut document.inst, &command);
		host.effects(&mut document, &effects);
		let runs = kframe::inst_field_runs(&document.inst, &SlateHost::locator("body"))
			.expect("field has runs");
		assert!(
			runs.runs.contains(&FieldRun { style, start: 0, end: 3 }),
			"style {style} spans [0,3)"
		);
	}
}

#[test]
fn rebind_after_page_switch_restores_runs() {
	let (mut document, mut host) = harness(vec![
		block("intro", Kind::Paragraph, "plain", &[]),
		block("rich", Kind::Paragraph, "styled text", &[(0, 0, 6)]),
	]);
	host.model.pages.push(Page {
		key:    "p2".into(),
		title:  "Second".into(),
		blocks: vec![block("other", Kind::Paragraph, "other page", &[(0, 0, 5)])],
	});
	host.model.active = 1;
	host.push_pages(&mut document.inst);
	host.push_blocks(&mut document.inst);
	assert!(host.rebind_active_fields(&mut document.inst));
	let runs = kframe::inst_field_runs(&document.inst, &SlateHost::locator("other"))
		.expect("field has runs after rebind");
	assert_eq!(runs.runs, vec![FieldRun { style: 0, start: 0, end: 5 }]);
}
