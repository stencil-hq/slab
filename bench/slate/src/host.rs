use std::path::{Path, PathBuf};

use serde::Deserialize;
use slab_kernel::{
	dispatch::{self, Effects, Event},
	frame::{self as kframe, FieldRun, FieldRuns, FieldSnapshot, Instance},
	slir,
};
use slab_native::{
	NativeDocument,
	view::{NativeShell, ShellEvent, ShellHost, ShellOptions},
};
use winit::{
	event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
	window::Window,
};

use crate::{
	clipboard::{
		Clipboard, MemoryClipboard, NativeClipboard, markdown_line, markdown_range, parse_markdown,
	},
	kind::{Kind, boolean, color, kind_for_prefix, number, text},
	menus::MenuState,
	model::{Block, Doc, codepoint_to_byte, numbered_labels, text_len},
	persist,
};

const PAGES_PARAM: u32 = 0;
const ACTIVE_PAGE_PARAM: u32 = 1;
const WORD_COUNT_PARAM: u32 = 2;
const BLOCKS_PARAM: u32 = 3;
const SLASH_OPEN_PARAM: u32 = 4;
const SLASH_ITEMS_PARAM: u32 = 5;
const SLASH_ANCHOR_PARAM: u32 = 6;
const CTX_OPEN_PARAM: u32 = 7;
const CTX_ANCHOR_PARAM: u32 = 9;
const SIDEBAR_OPEN_PARAM: u32 = 10;
const DRAG_OVER_PARAM: u32 = 11;
#[derive(Debug)]
pub struct AppEvent;

#[derive(Clone)]
struct HistoryEntry {
	before:        Vec<Block>,
	after:         Vec<Block>,
	before_fields: FieldSnapshot,
	after_fields:  FieldSnapshot,
}

pub struct SlateHost {
	pub model:         Doc,
	pub menus:         MenuState,
	clipboard:         Box<dyn Clipboard>,
	persist_path:      Option<PathBuf>,
	typing_ops:        u8,
	undo:              Vec<HistoryEntry>,
	redo:              Vec<HistoryEntry>,
	last_caret_x:      f64,
	last_block_window: (i32, i32),
}

impl Default for SlateHost {
	fn default() -> Self {
		let path = persist::default_path();
		let model = path
			.as_deref()
			.and_then(|path| persist::load(path).ok())
			.unwrap_or_else(Doc::seeded);
		Self::with_clipboard(model, Box::<NativeClipboard>::default(), path)
	}
}

impl SlateHost {
	pub fn new(model: Doc) -> Self {
		Self::with_clipboard(model, Box::<MemoryClipboard>::default(), None)
	}

	pub fn with_clipboard(
		model: Doc,
		clipboard: Box<dyn Clipboard>,
		persist_path: Option<PathBuf>,
	) -> Self {
		Self {
			model,
			menus: MenuState::default(),
			clipboard,
			persist_path,
			typing_ops: 0,
			undo: Vec::new(),
			redo: Vec::new(),
			last_caret_x: 0.0,
			last_block_window: (-1, -1),
		}
	}

	pub fn initialize(&mut self, inst: &mut Instance) {
		self.push_pages(inst);
		self.push_blocks(inst);
		self.push_sidebar(inst);
		self.push_menus(inst);
	}

	pub fn locator(key: &str) -> String {
		format!("#blocks-list~{}/key/col@1/row@1/text@0", slab_kernel::scene::escape_segment(key))
	}

	pub fn push_blocks(&self, inst: &mut Instance) {
		let blocks = &self.model.active_page().blocks;
		let labels = numbered_labels(blocks);
		let word_count: usize = blocks
			.iter()
			.skip(1)
			.map(|b| b.text.split_whitespace().count())
			.sum();
		assert!(kframe::inst_set_param(
			inst,
			WORD_COUNT_PARAM,
			&text(&format!("{word_count} WORDS")),
		));
		assert!(kframe::inst_set_list_len(inst, BLOCKS_PARAM, "", blocks.len() as i32));
		for (index, (block, label)) in blocks.iter().zip(labels).enumerate() {
			let index = index as i32;
			let props = block.kind.display_props();
			assert!(kframe::inst_set_list_key(inst, BLOCKS_PARAM, "", index, &block.key));
			for (field, value) in [
				("label", text(&label)),
				("checked", boolean(block.checked)),
				("text", text(&block.text)),
				("size", number(props.size)),
				("weight", number(props.weight)),
				("leading", number(props.leading)),
				("tracking", number(props.tracking)),
				("margin_top", number(props.margin_top)),
				("margin_bottom", number(props.margin_bottom)),
				("family", text(props.family)),
				("color", color(props.color)),
				("is_bullet", boolean(props.is_bullet)),
				("is_numbered", boolean(props.is_numbered)),
				("is_todo", boolean(props.is_todo)),
				("is_quote", boolean(props.is_quote)),
				("is_code", boolean(props.is_code)),
				("is_drag_over", boolean(self.menus.drag_over_key == block.key)),
				("is_divider", boolean(props.is_divider)),
			] {
				assert!(kframe::inst_set_list_field(inst, BLOCKS_PARAM, "", index, field, &value));
			}
		}
	}

	fn push_pages(&self, inst: &mut Instance) {
		assert!(kframe::inst_set_list_len(inst, PAGES_PARAM, "", self.model.pages.len() as i32));
		for (index, page) in self.model.pages.iter().enumerate() {
			assert!(kframe::inst_set_list_key(inst, PAGES_PARAM, "", index as i32, &page.key));
			assert!(kframe::inst_set_list_field(
				inst,
				PAGES_PARAM,
				"",
				index as i32,
				"title",
				&text(&page.title),
			));
			assert!(kframe::inst_set_list_field(
				inst,
				PAGES_PARAM,
				"",
				index as i32,
				"is_active",
				&boolean(index == self.model.active),
			));
		}
		assert!(kframe::inst_set_param(
			inst,
			ACTIVE_PAGE_PARAM,
			&text(&self.model.active_page().title),
		));
	}

	fn push_sidebar(&self, inst: &mut Instance) {
		assert!(kframe::inst_set_param(inst, SIDEBAR_OPEN_PARAM, &boolean(self.model.sidebar_open),));
	}

	fn push_menus(&self, inst: &mut Instance) {
		assert!(kframe::inst_set_param(inst, SLASH_OPEN_PARAM, &boolean(self.menus.slash_open)));
		assert!(kframe::inst_set_param(inst, SLASH_ANCHOR_PARAM, &text(&self.menus.slash_anchor)));
		assert!(kframe::inst_set_list_len(
			inst,
			SLASH_ITEMS_PARAM,
			"",
			self.menus.slash_items.len() as i32,
		));
		for (index, item) in self.menus.slash_items.iter().enumerate() {
			let index = index as i32;
			assert!(kframe::inst_set_list_key(inst, SLASH_ITEMS_PARAM, "", index, item.key));
			assert!(kframe::inst_set_list_field(
				inst,
				SLASH_ITEMS_PARAM,
				"",
				index,
				"label",
				&text(item.label),
			));
		}
		assert!(kframe::inst_set_param(inst, CTX_OPEN_PARAM, &boolean(self.menus.ctx_open)));
		assert!(kframe::inst_set_param(inst, CTX_ANCHOR_PARAM, &text(&self.menus.ctx_anchor)));
		assert!(kframe::inst_set_param(inst, DRAG_OVER_PARAM, &text(&self.menus.drag_over_key)));
	}

	fn save_now(&self) {
		if let Some(path) = &self.persist_path
			&& let Err(error) = persist::save(path, &self.model)
		{
			eprintln!("slate: save failed: {error}");
		}
	}

	fn bind_fields(&self, inst: &mut Instance, keys: &[String]) -> bool {
		for key in keys {
			let Some(block) = self
				.model
				.active_page()
				.blocks
				.iter()
				.find(|block| &block.key == key)
			else {
				return false;
			};
			let locator = Self::locator(key);
			if !kframe::inst_set_field_runs(inst, &locator, &block.runs) {
				return false;
			}
		}
		true
	}

	fn sync_fields(&self, inst: &mut Instance, keys: &[String]) -> bool {
		for key in keys {
			let Some(block) = self
				.model
				.active_page()
				.blocks
				.iter()
				.find(|block| &block.key == key)
			else {
				return false;
			};
			let locator = Self::locator(key);
			if kframe::inst_field_text(inst, &locator).as_deref() != Some(&block.text)
				&& !kframe::inst_set_field_text(inst, &locator, &block.text)
			{
				return false;
			}
			if !kframe::inst_set_field_runs(inst, &locator, &block.runs) {
				return false;
			}
		}
		true
	}

	/// Re-solves and binds only fields in the active virtual window.
	fn rebind_active_fields(&mut self, inst: &mut Instance) -> bool {
		self.last_block_window = (-1, -1);
		kframe::inst_frame_static(inst);
		let (start, _) = kframe::inst_each_window(inst, "blocks-list");
		if start >= 0 && !kframe::inst_set_item_extent(inst, "blocks-list", start, 28.0) {
			return false;
		}
		kframe::inst_frame_static(inst);
		self.sync_materialized_fields(inst)
	}

	fn sync_materialized_fields(&mut self, inst: &mut Instance) -> bool {
		let window = kframe::inst_each_window(inst, "blocks-list");
		if window == self.last_block_window {
			return true;
		}
		if window.0 < 0 || window.1 < window.0 {
			return false;
		}
		let blocks = &self.model.active_page().blocks;
		let start = usize::try_from(window.0).unwrap_or(0).min(blocks.len());
		let end = usize::try_from(window.1).unwrap_or(0).min(blocks.len());
		let keys: Vec<String> = blocks[start..end]
			.iter()
			.map(|block| block.key.clone())
			.collect();
		if !self.sync_fields(inst, &keys) || !self.bind_fields(inst, &keys) {
			return false;
		}
		self.last_block_window = window;
		true
	}

	fn snapshot(&self, inst: &mut Instance, keys: &[String]) -> Option<FieldSnapshot> {
		if !self.bind_fields(inst, keys) {
			return None;
		}
		let locators: Vec<_> = keys.iter().map(|key| Self::locator(key)).collect();
		let refs: Vec<_> = locators.iter().map(String::as_str).collect();
		kframe::inst_snapshot_fields(inst, &refs)
	}

	fn finish_transaction(
		&mut self,
		inst: &mut Instance,
		before: Vec<Block>,
		before_fields: FieldSnapshot,
		keys_after: &[String],
	) -> bool {
		self.push_blocks(inst);
		kframe::inst_frame_static(inst);
		if let Some(key) = keys_after.last()
			&& let Some(index) = self.model.block_index(key)
		{
			let index = i32::try_from(index).unwrap_or(i32::MAX);
			if !kframe::inst_reveal_item(inst, "blocks-list", index, 3) {
				return false;
			}
			kframe::inst_frame_static(inst);
		}
		if !self.sync_fields(inst, keys_after) {
			return false;
		}
		let locators: Vec<_> = keys_after.iter().map(|key| Self::locator(key)).collect();
		let refs: Vec<_> = locators.iter().map(String::as_str).collect();
		if !kframe::inst_commit_fields(inst, &refs) {
			return false;
		}
		let Some(after_fields) = kframe::inst_snapshot_fields(inst, &refs) else {
			return false;
		};
		self.undo.push(HistoryEntry {
			before,
			after: self.model.active_page().blocks.clone(),
			before_fields,
			after_fields,
		});
		self.redo.clear();
		self.save_now();
		true
	}

	fn refresh_after_snapshot(&mut self, inst: &mut Instance, keys: &[String]) -> bool {
		let locators: Vec<_> = keys.iter().map(|key| Self::locator(key)).collect();
		let refs: Vec<_> = locators.iter().map(String::as_str).collect();
		let Some(snapshot) = kframe::inst_snapshot_fields(inst, &refs) else {
			return false;
		};
		let Some(entry) = self.undo.last_mut() else {
			return false;
		};
		entry.after_fields = snapshot;
		true
	}

	pub fn split(&mut self, inst: &mut Instance, key: &str) -> bool {
		let Some(index) = self.model.block_index(key) else {
			return false;
		};
		let locator = Self::locator(key);
		let Some(caret) = kframe::inst_get_caret(inst, &locator) else {
			return false;
		};
		let keys_before = vec![key.to_owned()];
		let Some(before_fields) = self.snapshot(inst, &keys_before) else {
			return false;
		};
		let before = self.model.active_page().blocks.clone();
		let new_key = self.model.alloc_key("b");
		let block = &mut self.model.active_page_mut().blocks[index];
		let new_kind = block.kind.next_after_split();
		let (right_text, right_runs) = block.split_at(caret.caret);
		let mut right = Block::new(new_key.clone(), new_kind, right_text);
		right.runs = right_runs;
		self.model.active_page_mut().blocks.insert(index + 1, right);
		let keys_after = vec![key.to_owned(), new_key.clone()];
		if !self.finish_transaction(inst, before, before_fields, &keys_after) {
			return false;
		}
		kframe::inst_set_caret(inst, &Self::locator(&new_key), 0, 0)
			&& self.refresh_after_snapshot(inst, &keys_after)
	}

	pub fn merge_up(&mut self, inst: &mut Instance, key: &str) -> bool {
		let Some(index) = self.model.block_index(key) else {
			return false;
		};
		if index == 0 {
			return false;
		}
		let locator = Self::locator(key);
		let Some(caret) = kframe::inst_get_caret(inst, &locator) else {
			return false;
		};
		if caret.caret != 0 || caret.anchor != 0 {
			return false;
		}
		let previous_key = self.model.active_page().blocks[index - 1].key.clone();
		let keys_before = vec![previous_key.clone(), key.to_owned()];
		let Some(before_fields) = self.snapshot(inst, &keys_before) else {
			return false;
		};
		let before = self.model.active_page().blocks.clone();
		let removed = self.model.active_page_mut().blocks.remove(index);
		let junction = self.model.active_page_mut().blocks[index - 1].append(&removed);
		let keys_after = vec![previous_key.clone()];
		if !self.finish_transaction(inst, before, before_fields, &keys_after) {
			return false;
		}
		kframe::inst_set_caret(inst, &Self::locator(&previous_key), junction, junction)
			&& self.refresh_after_snapshot(inst, &keys_after)
	}

	pub fn merge_down(&mut self, inst: &mut Instance, key: &str) -> bool {
		let Some(index) = self.model.block_index(key) else {
			return false;
		};
		let blocks = &self.model.active_page().blocks;
		if index + 1 >= blocks.len() {
			return false;
		}
		let locator = Self::locator(key);
		let Some(caret) = kframe::inst_get_caret(inst, &locator) else {
			return false;
		};
		if caret.caret != text_len(&blocks[index].text) || caret.anchor != caret.caret {
			return false;
		}
		let next_key = blocks[index + 1].key.clone();
		let keys_before = vec![key.to_owned(), next_key];
		let Some(before_fields) = self.snapshot(inst, &keys_before) else {
			return false;
		};
		let before = self.model.active_page().blocks.clone();
		let removed = self.model.active_page_mut().blocks.remove(index + 1);
		let junction = self.model.active_page_mut().blocks[index].append(&removed);
		let keys_after = vec![key.to_owned()];
		if !self.finish_transaction(inst, before, before_fields, &keys_after) {
			return false;
		}
		kframe::inst_set_caret(inst, &locator, junction, junction)
			&& self.refresh_after_snapshot(inst, &keys_after)
	}

	pub fn insert_below(&mut self, inst: &mut Instance, key: &str) -> bool {
		let Some(index) = self.model.block_index(key) else {
			return false;
		};
		let keys_before = vec![key.to_owned()];
		let Some(before_fields) = self.snapshot(inst, &keys_before) else {
			return false;
		};
		let before = self.model.active_page().blocks.clone();
		let new_key = self.model.alloc_key("b");
		self
			.model
			.active_page_mut()
			.blocks
			.insert(index + 1, Block::new(new_key.clone(), Kind::Paragraph, ""));
		let keys_after = vec![key.to_owned(), new_key.clone()];
		if !self.finish_transaction(inst, before, before_fields, &keys_after) {
			return false;
		}
		kframe::inst_set_caret(inst, &Self::locator(&new_key), 0, 0)
			&& self.refresh_after_snapshot(inst, &keys_after)
	}

	pub fn toggle_checked(&mut self, inst: &mut Instance, key: &str) -> bool {
		let Some(index) = self.model.block_index(key) else {
			return false;
		};
		let keys = vec![key.to_owned()];
		let Some(before_fields) = self.snapshot(inst, &keys) else {
			return false;
		};
		let before = self.model.active_page().blocks.clone();
		self.model.active_page_mut().blocks[index].checked ^= true;
		self.finish_transaction(inst, before, before_fields, &keys)
	}

	/// Toggles an inline style over the focused block's selection (kernel-side
	/// spans; the model picks them up through the next change echo).
	pub fn toggle_style(&mut self, inst: &mut Instance, key: &str, style: u32) -> bool {
		if self.model.block_index(key).is_none() {
			return false;
		}
		kframe::inst_toggle_style(inst, &Self::locator(key), style)
	}

	pub fn navigate(&mut self, inst: &mut Instance, key: &str, direction: &str) -> bool {
		let Some(index) = self.model.block_index(key) else {
			return false;
		};
		let source_locator = Self::locator(key);
		let Some(source) = kframe::inst_get_caret(inst, &source_locator) else {
			return false;
		};
		let blocks = &self.model.active_page().blocks;
		let (destination, offset, vertical) = match direction {
			"nav_left" if source.caret == 0 && source.anchor == 0 && index > 0 => {
				(index - 1, text_len(&blocks[index - 1].text), false)
			},
			"nav_right"
				if source.caret == text_len(&blocks[index].text)
					&& source.anchor == source.caret
					&& index + 1 < blocks.len() =>
			{
				(index + 1, 0, false)
			},
			"nav_up" if index > 0 => (index - 1, text_len(&blocks[index - 1].text), true),
			"nav_down" if index + 1 < blocks.len() => (index + 1, 0, true),
			_ => return false,
		};
		let destination = Self::locator(&blocks[destination].key);
		if vertical {
			let goal_x = if source.goal_x >= 0.0 {
				source.goal_x
			} else {
				self.last_caret_x.max(0.0)
			};
			kframe::inst_set_caret_goal(inst, &destination, offset, offset, goal_x)
		} else {
			kframe::inst_set_caret(inst, &destination, offset, offset)
		}
	}

	pub fn echo_change(
		&mut self,
		inst: &mut Instance,
		key: &str,
		text_value: &str,
		runs: &str,
	) -> bool {
		let Some(index) = self.model.block_index(key) else {
			return false;
		};
		let parsed = parse_runs(runs).unwrap_or_default();
		{
			let block = &mut self.model.active_page_mut().blocks[index];
			block.text.clear();
			block.text.push_str(text_value);
			block.runs = parsed;
		}
		self.model.sync_title();
		self.typing_ops = self.typing_ops.saturating_add(1);
		if self.typing_ops >= 8 {
			self.typing_ops = 0;
			self.save_now();
		}
		if let Some(filter) = text_value.strip_prefix('/') {
			self
				.menus
				.open_slash(key, Self::locator(key), filter, false);
			self.push_menus(inst);
			return true;
		}
		if self.menus.slash_open && self.menus.slash_block == key {
			self.menus.close_slash();
			self.push_menus(inst);
		}
		if self.model.active_page().blocks[index].kind != Kind::Paragraph {
			return true;
		}
		let Some(space) = text_value.find(' ') else {
			return true;
		};
		let prefix = &text_value[..space];
		let Some(kind) = kind_for_prefix(prefix) else {
			return true;
		};
		let remove = i32::try_from(prefix.chars().count() + 1).unwrap_or(i32::MAX);
		let keys = vec![key.to_owned()];
		let Some(before_fields) = self.snapshot(inst, &keys) else {
			return false;
		};
		let before = self.model.active_page().blocks.clone();
		{
			let block = &mut self.model.active_page_mut().blocks[index];
			block.kind = kind;
			block.text = block.text[space + 1..].to_owned();
			for run in &mut block.runs.runs {
				run.start = (run.start - remove).max(0);
				run.end = (run.end - remove).max(0);
			}
			block.runs.runs.retain(|run| run.start < run.end);
		}
		if !self.finish_transaction(inst, before, before_fields, &keys) {
			return false;
		}
		kframe::inst_set_caret(inst, &Self::locator(key), 0, 0)
			&& self.refresh_after_snapshot(inst, &keys)
	}

	pub fn slash_pick(&mut self, inst: &mut Instance, item_key: &str) -> bool {
		let Some(item) = self
			.menus
			.slash_items
			.iter()
			.find(|item| item.key == item_key)
			.copied()
		else {
			return false;
		};
		let key = self.menus.slash_block.clone();
		let Some(index) = self.model.block_index(&key) else {
			return false;
		};
		let keys = vec![key.clone()];
		let Some(before_fields) = self.snapshot(inst, &keys) else {
			return false;
		};
		let before = self.model.active_page().blocks.clone();
		let block = &mut self.model.active_page_mut().blocks[index];
		block.kind = item.kind;
		if !self.menus.turn_into && block.text.starts_with('/') {
			let remove = i32::try_from(block.text.chars().count()).unwrap_or(i32::MAX);
			block.text.clear();
			for run in &mut block.runs.runs {
				run.start = (run.start - remove).max(0);
				run.end = (run.end - remove).max(0);
			}
			block.runs.runs.retain(|run| run.start < run.end);
		}
		self.menus.close_slash();
		self.push_menus(inst);
		if !self.finish_transaction(inst, before, before_fields, &keys) {
			return false;
		}
		kframe::inst_frame_static(inst);
		if !self.sync_fields(inst, &keys) || !self.bind_fields(inst, &keys) {
			return false;
		}
		let item_index = i32::try_from(index).unwrap_or(i32::MAX);
		if !kframe::inst_focus_item(inst, "blocks-list", item_index)
			|| !kframe::inst_reveal_item(inst, "blocks-list", item_index, 1)
		{
			return false;
		}
		self.refresh_after_snapshot(inst, &keys)
	}

	pub fn dismiss_menus(&mut self, inst: &mut Instance) {
		self.menus.close_slash();
		self.menus.close_context();
		self.push_menus(inst);
	}

	pub fn open_context(&mut self, inst: &mut Instance, key: &str) -> bool {
		if self.model.block_index(key).is_none() {
			return false;
		}
		self.menus.ctx_open = true;
		self.menus.ctx_block = key.to_owned();
		self.menus.ctx_anchor =
			format!("#blocks-list~{}/key", slab_kernel::scene::escape_segment(key));
		self.push_menus(inst);
		true
	}

	pub fn delete_block(&mut self, inst: &mut Instance, key: &str) -> bool {
		let Some(index) = self.model.block_index(key) else {
			return false;
		};
		let keys_before = vec![key.to_owned()];
		let Some(before_fields) = self.snapshot(inst, &keys_before) else {
			return false;
		};
		let before = self.model.active_page().blocks.clone();
		self.model.active_page_mut().blocks.remove(index);
		if self.model.active_page().blocks.is_empty() {
			let new_key = self.model.alloc_key("b");
			self
				.model
				.active_page_mut()
				.blocks
				.push(Block::new(new_key, Kind::Paragraph, ""));
		}
		let keys_after: Vec<_> = self
			.model
			.active_page()
			.blocks
			.iter()
			.map(|block| block.key.clone())
			.collect();
		self.menus.close_context();
		self.push_menus(inst);
		self.finish_transaction(inst, before, before_fields, &keys_after)
	}

	pub fn duplicate_block(&mut self, inst: &mut Instance, key: &str) -> bool {
		let Some(index) = self.model.block_index(key) else {
			return false;
		};
		let keys_before = vec![key.to_owned()];
		let Some(before_fields) = self.snapshot(inst, &keys_before) else {
			return false;
		};
		let before = self.model.active_page().blocks.clone();
		let mut copy = self.model.active_page().blocks[index].clone();
		copy.key = self.model.alloc_key("b");
		let copy_key = copy.key.clone();
		self.model.active_page_mut().blocks.insert(index + 1, copy);
		let keys_after = vec![key.to_owned(), copy_key];
		self.menus.close_context();
		self.push_menus(inst);
		self.finish_transaction(inst, before, before_fields, &keys_after)
	}

	pub fn turn_into_menu(&mut self, inst: &mut Instance, key: &str) -> bool {
		if self.model.block_index(key).is_none() {
			return false;
		}
		self.menus.close_context();
		self.menus.open_slash(key, Self::locator(key), "", true);
		self.push_menus(inst);
		true
	}

	pub fn copy_block(&mut self, inst: &Instance, key: &str) -> bool {
		let Some(block) = self
			.model
			.block_index(key)
			.map(|index| &self.model.active_page().blocks[index])
		else {
			return false;
		};
		let selected = kframe::inst_get_caret(inst, &Self::locator(key))
			.filter(|caret| caret.anchor != caret.caret)
			.and_then(|caret| {
				let lo = caret.anchor.min(caret.caret);
				let hi = caret.anchor.max(caret.caret);
				let expected =
					&block.text[codepoint_to_byte(&block.text, lo)..codepoint_to_byte(&block.text, hi)];
				slab_native::input::selection_text(inst).filter(|selected| selected == expected)
			});
		let value = selected.unwrap_or_else(|| markdown_line(block, &block.text));
		self.clipboard.set(&value)
	}

	pub fn cut_block(&mut self, inst: &mut Instance, key: &str) -> bool {
		let Some(index) = self.model.block_index(key) else {
			return false;
		};
		let locator = Self::locator(key);
		let selection =
			kframe::inst_get_caret(inst, &locator).filter(|caret| caret.anchor != caret.caret);
		let Some(caret) = selection else {
			return self.copy_block(inst, key) && self.delete_block(inst, key);
		};
		let lo = caret.anchor.min(caret.caret);
		let hi = caret.anchor.max(caret.caret);
		let selected = {
			let block = &self.model.active_page().blocks[index];
			block.text[codepoint_to_byte(&block.text, lo)..codepoint_to_byte(&block.text, hi)]
				.to_owned()
		};
		if !self.clipboard.set(&selected) {
			return false;
		}
		let keys = vec![key.to_owned()];
		let Some(before_fields) = self.snapshot(inst, &keys) else {
			return false;
		};
		let before = self.model.active_page().blocks.clone();
		let mut suffix = self.model.active_page().blocks[index].clone();
		let (suffix_text, suffix_runs) = suffix.split_at(hi);
		suffix.text = suffix_text;
		suffix.runs = suffix_runs;
		let block = &mut self.model.active_page_mut().blocks[index];
		let _ = block.split_at(lo);
		block.append(&suffix);
		if !self.finish_transaction(inst, before, before_fields, &keys) {
			return false;
		}
		kframe::inst_set_caret(inst, &locator, lo, lo) && self.refresh_after_snapshot(inst, &keys)
	}

	#[cfg(test)]
	fn set_clipboard_text(&mut self, text: &str) {
		let _ = self.clipboard.set(text);
	}

	fn clipboard_event(etype: u32, mods: u32, text: String) -> Event {
		Event {
			etype,
			x: 0.0,
			y: 0.0,
			dx: 0.0,
			dy: 0.0,
			button: 0,
			clicks: 0,
			key: String::new(),
			text,
			clauses: Vec::new(),
			mods,
		}
	}

	fn apply_dispatched(&mut self, inst: &mut Instance, effects: &Effects) {
		if let Some(edit) = &effects.range_edit {
			let _ = self.range_clipboard(inst, edit);
		}
		if effects.has_caret {
			self.last_caret_x = effects.caret_x;
		}
		for index in 0..effects.sig_name.len() {
			let name = slir::str_at(inst.doc(), effects.sig_name[index]).to_owned();
			let text = effects
				.sig_text
				.get(index)
				.map_or("", String::as_str)
				.to_owned();
			let runs = effects
				.sig_runs
				.get(index)
				.map_or("", String::as_str)
				.to_owned();
			let item = effects.sig_item.get(index).cloned().unwrap_or_default();
			self.route(inst, &name, &item, &text, &runs, effects.sig_meta.get(index));
		}
	}

	pub fn smart_paste(&mut self, inst: &mut Instance, key: &str, mods: u32) -> bool {
		let Some(value) = self.clipboard.get() else {
			return false;
		};
		if value.contains('\n') {
			self.paste_text(inst, key, &value)
		} else {
			let effects =
				kframe::inst_dispatch(inst, &Self::clipboard_event(dispatch::E_PASTE, mods, value));
			self.apply_dispatched(inst, &effects);
			true
		}
	}

	pub fn smart_copy_cut(&mut self, inst: &mut Instance, cut: bool, mods: u32) -> bool {
		let selection = slab_native::input::selection_text(inst).filter(|text| !text.is_empty());
		let etype = if cut {
			dispatch::E_CUT
		} else {
			dispatch::E_COPY
		};
		let effects = kframe::inst_dispatch(inst, &Self::clipboard_event(etype, mods, String::new()));
		if effects.range_edit.is_none()
			&& let Some(selection) = selection
			&& !self.clipboard.set(&selection)
		{
			return false;
		}
		self.apply_dispatched(inst, &effects);
		true
	}

	#[cfg(test)]
	fn clipboard_text(&mut self) -> Option<String> {
		self.clipboard.get()
	}

	pub fn paste_from_clipboard(&mut self, inst: &mut Instance, key: &str) -> bool {
		let Some(text) = self.clipboard.get() else {
			return false;
		};
		self.paste_text(inst, key, &text)
	}

	pub fn paste_text(&mut self, inst: &mut Instance, key: &str, text_value: &str) -> bool {
		let Some(index) = self.model.block_index(key) else {
			return false;
		};
		if !text_value.contains('\n') {
			let locator = Self::locator(key);
			let Some(caret) = kframe::inst_get_caret(inst, &locator) else {
				return false;
			};
			let keys = vec![key.to_owned()];
			let Some(before_fields) = self.snapshot(inst, &keys) else {
				return false;
			};
			let before = self.model.active_page().blocks.clone();
			let lo = caret.anchor.min(caret.caret);
			let hi = caret.anchor.max(caret.caret);
			let mut suffix = self.model.active_page().blocks[index].clone();
			let (suffix_text, suffix_runs) = suffix.split_at(hi);
			suffix.text = suffix_text;
			suffix.runs = suffix_runs;
			let block = &mut self.model.active_page_mut().blocks[index];
			let _ = block.split_at(lo);
			block.text.push_str(text_value);
			block.append(&suffix);
			if !self.finish_transaction(inst, before, before_fields, &keys) {
				return false;
			}
			let after = lo.saturating_add(text_len(text_value));
			return kframe::inst_set_caret(inst, &locator, after, after)
				&& self.refresh_after_snapshot(inst, &keys);
		}
		let parsed = parse_markdown(text_value);
		if parsed.is_empty() {
			return false;
		}
		let keys_before = vec![key.to_owned()];
		let Some(before_fields) = self.snapshot(inst, &keys_before) else {
			return false;
		};
		let before = self.model.active_page().blocks.clone();
		let mut inserted = Vec::with_capacity(parsed.len());
		for (kind, checked, text_value) in parsed {
			let new_key = self.model.alloc_key("b");
			let mut block = Block::new(new_key.clone(), kind, text_value);
			block.checked = checked;
			inserted.push((new_key, block));
		}
		let mut keys_after = vec![key.to_owned()];
		keys_after.extend(inserted.iter().map(|(key, _)| key.clone()));
		self
			.model
			.active_page_mut()
			.blocks
			.splice(index + 1..index + 1, inserted.into_iter().map(|(_, block)| block));
		self.finish_transaction(inst, before, before_fields, &keys_after)
	}

	pub fn drag_drop(&mut self, inst: &mut Instance, source: &str, target: &str) -> bool {
		let (Some(source_index), Some(target_index)) =
			(self.model.block_index(source), self.model.block_index(target))
		else {
			return false;
		};
		if source_index == target_index {
			return true;
		}
		let keys_before: Vec<_> = self
			.model
			.active_page()
			.blocks
			.iter()
			.map(|block| block.key.clone())
			.collect();
		let Some(before_fields) = self.snapshot(inst, &keys_before) else {
			return false;
		};
		let before = self.model.active_page().blocks.clone();
		let moving = self.model.active_page_mut().blocks.remove(source_index);
		let destination = if source_index < target_index {
			target_index - 1
		} else {
			target_index
		};
		self
			.model
			.active_page_mut()
			.blocks
			.insert(destination, moving);
		let keys_after: Vec<_> = self
			.model
			.active_page()
			.blocks
			.iter()
			.map(|block| block.key.clone())
			.collect();
		self.menus.dragged = None;
		self.menus.drag_over_key.clear();
		self.push_menus(inst);
		self.finish_transaction(inst, before, before_fields, &keys_after)
	}

	fn endpoint(&self, locator: &str) -> Option<usize> {
		self
			.model
			.active_page()
			.blocks
			.iter()
			.position(|block| Self::locator(&block.key) == locator)
	}

	pub fn range_clipboard(
		&mut self,
		inst: &mut Instance,
		edit: &slab_kernel::dispatch::RangeEdit,
	) -> bool {
		use slab_kernel::dispatch::{RANGE_EDIT_COPY, RANGE_EDIT_CUT};
		if !matches!(edit.kind, RANGE_EDIT_COPY | RANGE_EDIT_CUT) {
			return false;
		}
		let (Some(anchor), Some(head)) =
			(self.endpoint(&edit.anchor.key), self.endpoint(&edit.head.key))
		else {
			return false;
		};
		let ((start, start_offset), (end, end_offset)) =
			if (anchor, edit.anchor.offset) <= (head, edit.head.offset) {
				((anchor, edit.anchor.offset), (head, edit.head.offset))
			} else {
				((head, edit.head.offset), (anchor, edit.anchor.offset))
			};
		let copied =
			markdown_range(&self.model.active_page().blocks, start, start_offset, end, end_offset);
		if !self.clipboard.set(&copied) {
			return false;
		}
		if edit.kind == RANGE_EDIT_COPY {
			return true;
		}
		let keys_before: Vec<_> = self.model.active_page().blocks[start..=end]
			.iter()
			.map(|block| block.key.clone())
			.collect();
		let Some(before_fields) = self.snapshot(inst, &keys_before) else {
			return false;
		};
		let before = self.model.active_page().blocks.clone();
		let mut suffix = self.model.active_page().blocks[end].clone();
		let (suffix_text, suffix_runs) = suffix.split_at(end_offset);
		suffix.text = suffix_text;
		suffix.runs = suffix_runs;
		let first = &mut self.model.active_page_mut().blocks[start];
		let _ = first.split_at(start_offset);
		first.append(&suffix);
		if end > start {
			self.model.active_page_mut().blocks.drain(start + 1..=end);
		}
		let key = self.model.active_page().blocks[start].key.clone();
		self.finish_transaction(inst, before, before_fields, &[key])
	}

	pub fn undo(&mut self, inst: &mut Instance) -> bool {
		let Some(entry) = self.undo.pop() else {
			return false;
		};
		self.model.active_page_mut().blocks = entry.before.clone();
		self.model.sync_title();
		self.push_blocks(inst);
		kframe::inst_frame_static(inst);
		let restored = kframe::inst_restore_fields(inst, &entry.before_fields);
		if restored {
			self.redo.push(entry);
			self.save_now();
		} else {
			self.undo.push(entry);
		}
		restored
	}

	pub fn redo(&mut self, inst: &mut Instance) -> bool {
		let Some(entry) = self.redo.pop() else {
			return false;
		};
		self.model.active_page_mut().blocks = entry.after.clone();
		self.model.sync_title();
		self.push_blocks(inst);
		kframe::inst_frame_static(inst);
		let restored = kframe::inst_restore_fields(inst, &entry.after_fields);
		if restored {
			self.undo.push(entry);
			self.save_now();
		} else {
			self.redo.push(entry);
		}
		restored
	}

	fn route(
		&mut self,
		inst: &mut Instance,
		name: &str,
		item: &str,
		text: &str,
		runs: &str,
		meta: Option<&slab_kernel::dispatch::SigMeta>,
	) {
		if !runs.is_empty() {
			let _ = self.echo_change(inst, item, text, runs);
			return;
		}
		match name {
			"split" => {
				let _ = self.split(inst, item);
			},
			"merge_up" => {
				let _ = self.merge_up(inst, item);
			},
			"merge_down" => {
				let _ = self.merge_down(inst, item);
			},
			"nav_up" | "nav_down" | "nav_left" | "nav_right" => {
				let _ = self.navigate(inst, item, name);
			},
			"insert_below" => {
				let _ = self.insert_below(inst, item);
			},
			"toggle_checked" => {
				let _ = self.toggle_checked(inst, item);
			},
			"slash_pick" => {
				let _ = self.slash_pick(inst, item);
			},
			"dismiss_menus" => self.dismiss_menus(inst),
			"smart_paste" => {
				let _ = self.smart_paste(inst, item, meta.map_or(0, |meta| meta.mods));
			},
			"smart_copy" | "smart_cut" => {
				let _ =
					self.smart_copy_cut(inst, name == "smart_cut", meta.map_or(0, |meta| meta.mods));
			},
			"ctx_open_menu" => {
				let _ = self.open_context(inst, item);
			},
			"ctx_copy" => {
				let key = self.menus.ctx_block.clone();
				let _ = self.copy_block(inst, &key);
				self.menus.close_context();
				self.push_menus(inst);
			},
			"ctx_cut" => {
				let key = self.menus.ctx_block.clone();
				let _ = self.cut_block(inst, &key);
				self.menus.close_context();
				self.push_menus(inst);
			},
			"ctx_paste" => {
				let key = self.menus.ctx_block.clone();
				let _ = self.paste_from_clipboard(inst, &key);
				self.menus.close_context();
				self.push_menus(inst);
			},
			"ctx_duplicate" => {
				let key = self.menus.ctx_block.clone();
				let _ = self.duplicate_block(inst, &key);
			},
			"ctx_turn_into" => {
				let key = self.menus.ctx_block.clone();
				let _ = self.turn_into_menu(inst, &key);
			},
			"ctx_delete" => {
				let key = self.menus.ctx_block.clone();
				let _ = self.delete_block(inst, &key);
			},
			"block_drag" => {
				if self.menus.dragged.is_none() {
					self.menus.dragged = Some(item.to_owned());
				}
				if let Some(meta) = meta {
					self.menus.drag_over_key = self
						.model
						.active_page()
						.blocks
						.iter()
						.find(|block| {
							meta
								.hit_key
								.contains(&format!("~{}/", slab_kernel::scene::escape_segment(&block.key)))
						})
						.map_or_else(String::new, |block| block.key.clone());
				}
				self.push_blocks(inst);
				self.push_menus(inst);
			},
			"block_drop" => {
				let source = meta
					.and_then(|meta| (!meta.src_item.is_empty()).then_some(meta.src_item.as_str()))
					.or(self.menus.dragged.as_deref())
					.unwrap_or("")
					.to_owned();
				let _ = self.drag_drop(inst, &source, item);
			},
			"block_drag_end" => {
				self.menus.dragged = None;
				self.menus.drag_over_key.clear();
				self.push_blocks(inst);
				self.push_menus(inst);
			},
			"style_bold" => {
				let _ = self.toggle_style(inst, item, 0);
			},
			"style_italic" => {
				let _ = self.toggle_style(inst, item, 1);
			},
			"style_code" => {
				let _ = self.toggle_style(inst, item, 4);
			},
			"undo" => {
				let _ = self.undo(inst);
			},
			"redo" => {
				let _ = self.redo(inst);
			},
			"toggle_sidebar" => {
				self.model.sidebar_open ^= true;
				self.push_sidebar(inst);
				self.save_now();
			},
			"new_page" => {
				self.model.active = self.model.add_page("Untitled");
				self.push_pages(inst);
				self.push_blocks(inst);
				let _ = self.rebind_active_fields(inst);
				self.save_now();
			},
			"open_page" => {
				if let Some(index) = self.model.pages.iter().position(|page| page.key == item) {
					self.model.active = index;
					self.push_pages(inst);
					self.push_blocks(inst);
					let _ = self.rebind_active_fields(inst);
					self.undo.clear();
					self.redo.clear();
					self.save_now();
				}
			},
			_ => {},
		}
	}
}

impl ShellHost<AppEvent> for SlateHost {
	fn effects(&mut self, document: &mut NativeDocument, effects: &Effects) {
		let _ = self.sync_materialized_fields(&mut document.inst);
		self.apply_dispatched(&mut document.inst, effects);
	}

	fn user_event(
		&mut self,
		_document: &mut NativeDocument,
		_window: &Window,
		_event_loop: &ActiveEventLoop,
		_event: AppEvent,
	) -> bool {
		false
	}
}

#[derive(Deserialize)]
struct RunsPayload {
	#[serde(rename = "rev")]
	revision: u64,
	runs:     Vec<RunPayload>,
}

#[derive(Deserialize)]
struct RunPayload {
	style: u32,
	start: i32,
	end:   i32,
}

fn parse_runs(payload: &str) -> Option<FieldRuns> {
	let payload: RunsPayload = serde_json::from_str(payload).ok()?;
	if payload
		.runs
		.iter()
		.any(|run| run.start < 0 || run.start > run.end)
	{
		return None;
	}
	Some(FieldRuns {
		revision: payload.revision,
		runs:     payload
			.runs
			.into_iter()
			.map(|run| FieldRun { style: run.style, start: run.start, end: run.end })
			.collect(),
	})
}

pub fn compile_document() -> Result<NativeDocument, String> {
	let source = include_str!("../doc/editor.slab");
	let (document, diagnostics) = slab_compile::compile(source, &Default::default());
	let document =
		document.ok_or_else(|| format!("editor.slab failed to compile: {:?}", diagnostics.0))?;
	NativeDocument::decode(&slab_slir::write(&document))
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
	let mut document = compile_document()?;
	let font_dir = Path::new("/work/stencil/research/slate/assets/fonts");
	for name in
		["BerkeleyMonoNerdFont-Regular.ttf", "BerkeleyMono-Regular.ttf", "Berkeley Mono Regular.ttf"]
	{
		if let Ok(bytes) = std::fs::read(font_dir.join(name)) {
			let _ = document.register_font("Berkeley Mono", bytes);
			break;
		}
	}

	let fallbacks = [
		"/System/Library/Fonts/Apple Color Emoji.ttc",
		"/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
		"/System/Library/Fonts/Kohinoor.ttc",
		"/System/Library/Fonts/SFArabic.ttf",
		"/System/Library/Fonts/SFHebrew.ttf",
	];
	for path in fallbacks {
		if let Ok(bytes) = std::fs::read(path) {
			let name = Path::new(path).file_stem().unwrap().to_string_lossy();
			let _ok = document.register_font(&name, bytes);
		}
	}
	let mut host = SlateHost::default();
	host.initialize(&mut document.inst);
	let _ = host.rebind_active_fields(&mut document.inst);
	let event_loop = EventLoop::<ShellEvent<AppEvent>>::with_user_event().build()?;
	event_loop.set_control_flow(ControlFlow::Wait);
	let options =
		ShellOptions { title: "Slate".into(), width: 1360.0, height: 860.0, ..Default::default() };
	let mut application = NativeShell::new(document, options, event_loop.create_proxy(), host);
	event_loop.run_app(&mut application)?;
	Ok(())
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod host_tests;
