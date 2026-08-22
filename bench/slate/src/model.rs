use slab_kernel::{
	edit::{STYLE_BOLD, STYLE_CODE, STYLE_ITALIC},
	frame::{FieldRun, FieldRuns},
};

use crate::kind::Kind;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
	pub key:     String,
	pub kind:    Kind,
	pub checked: bool,
	pub text:    String,
	pub runs:    FieldRuns,
}

impl Block {
	pub fn new(key: String, kind: Kind, text: impl Into<String>) -> Self {
		Self { key, kind, checked: false, text: text.into(), runs: FieldRuns::default() }
	}

	pub fn split_at(&mut self, offset: i32) -> (String, FieldRuns) {
		let at = clamp_offset(&self.text, offset);
		let byte = codepoint_to_byte(&self.text, at);
		let right_text = self.text.split_off(byte);
		let mut left = Vec::new();
		let mut right = Vec::new();
		for run in &self.runs.runs {
			if run.start < at {
				left.push(FieldRun { style: run.style, start: run.start, end: run.end.min(at) });
			}
			if run.end > at {
				right.push(FieldRun {
					style: run.style,
					start: run.start.max(at) - at,
					end:   run.end - at,
				});
			}
		}
		let revision = self.runs.revision;
		self.runs.runs = left;
		(right_text, FieldRuns { revision, runs: right })
	}

	pub fn append(&mut self, other: &Block) -> i32 {
		let junction = text_len(&self.text);
		self.text.push_str(&other.text);
		self
			.runs
			.runs
			.extend(other.runs.runs.iter().map(|run| FieldRun {
				style: run.style,
				start: run.start + junction,
				end:   run.end + junction,
			}));
		self.runs.revision = self.runs.revision.max(other.runs.revision);
		self
			.runs
			.runs
			.sort_unstable_by_key(|run| (run.style, run.start, run.end));
		junction
	}
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
	pub key:    String,
	pub title:  String,
	pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Doc {
	pub pages:        Vec<Page>,
	pub active:       usize,
	pub next_id:      u64,
	pub sidebar_open: bool,
}

impl Doc {
	pub fn seeded() -> Self {
		let mut doc =
			Self { pages: Vec::new(), active: 0, next_id: 1, sidebar_open: true };
		let page_key = doc.alloc_key("p");

		let mut welcome = Page {
			key:    page_key.clone(),
			title:  "Welcome to Slate ✨".into(),
			blocks: Vec::new(),
		};

		let para = |doc: &mut Doc, text: &str| Block::new(doc.alloc_key("b"), Kind::Paragraph, text);

		fn mark(runs: &mut Vec<FieldRun>, style: u32, text: &str, needle: &str) {
			if let Some(at) = text.find(needle) {
				let start = crate::model::text_len(&text[..at]);
				let len = crate::model::text_len(needle);
				runs.push(FieldRun { style, start, end: start + len });
			}
		}

		welcome
			.blocks
			.push(Block::new(doc.alloc_key("b"), Kind::Title, "Welcome to Slate ✨"));

		let mut intro = para(
			&mut doc,
			"A tiny Notion-shaped editor written in Rust on wgpu — every glyph shaped, hinted, and \
			 composited on the GPU.",
		);
		mark(&mut intro.runs.runs, STYLE_BOLD, &intro.text, "Rust");
		welcome.blocks.push(intro);

		welcome
			.blocks
			.push(Block::new(doc.alloc_key("b"), Kind::H1, "Typography"));
		let mut rich = para(
			&mut doc,
			"Inline styles stay honest under editing: bold, italic, inline_code(), and any mix of \
			 the three.",
		);
		mark(&mut rich.runs.runs, STYLE_BOLD, &rich.text, "bold");
		mark(&mut rich.runs.runs, STYLE_ITALIC, &rich.text, "italic");
		mark(&mut rich.runs.runs, STYLE_CODE, &rich.text, "inline_code()");
		welcome.blocks.push(rich);

		welcome.blocks.push(para(
			&mut doc,
			"Headings run 700–800, body sits at 400, and list chrome floats at 500 — all pulled from \
			 the same variable family.",
		));

		welcome
			.blocks
			.push(Block::new(doc.alloc_key("b"), Kind::H2, "Emoji & shaping"));
		welcome.blocks.push(para(
			&mut doc,
			"😀 🦀 ✨ 👨‍👩‍👧‍👦 👍🏽 🇹🇷 🌈 🔥 🎯 — ZWJ families, skin tones, and flags rasterized from the \
			 system color font.",
		));
		welcome.blocks.push(para(
			&mut doc,
			"Bidi: مرحبا بالعالم · שלום עולם · नमस्ते · こんにちは 你好 안녕하세요 — five scripts, one \
			 line, correct reordering.",
		));

		welcome
			.blocks
			.push(Block::new(doc.alloc_key("b"), Kind::H2, "Blocks"));

		let mut t1 = Block::new(doc.alloc_key("b"), Kind::Todo, "Ship the GPU text renderer");
		t1.checked = true;
		welcome.blocks.push(t1);

		let mut t2 = Block::new(doc.alloc_key("b"), Kind::Todo, "Soft shadows, rounded everything");
		t2.checked = true;
		welcome.blocks.push(t2);

		welcome
			.blocks
			.push(Block::new(doc.alloc_key("b"), Kind::Todo, "Multiplayer (someday)"));
		welcome.blocks.push(Block::new(
			doc.alloc_key("b"),
			Kind::Bullet,
			"Type / anywhere for the block menu",
		));
		welcome.blocks.push(Block::new(
			doc.alloc_key("b"),
			Kind::Bullet,
			"Enter splits blocks; Backspace at the start merges them back",
		));
		welcome.blocks.push(Block::new(
			doc.alloc_key("b"),
			Kind::Numbered,
			"Select inside a block with the mouse",
		));
		welcome.blocks.push(Block::new(
			doc.alloc_key("b"),
			Kind::Numbered,
			"Drag past its edge to select whole blocks",
		));
		welcome.blocks.push(Block::new(
			doc.alloc_key("b"),
			Kind::Quote,
			"Good typography is invisible. Great typography is Slate.",
		));
		welcome.blocks.push(Block::new(
			doc.alloc_key("b"),
			Kind::Code,
			"fn main() {\n    let mood = \"🚀 shipping\";\n    println!(\"slate says {mood}\");\n}",
		));
		welcome
			.blocks
			.push(Block::new(doc.alloc_key("b"), Kind::Divider, ""));

		let keys = para(
			&mut doc,
			"⌘\\ sidebar · ⌘Z undo · ⌘B/I/E styles · ⇧⌘↑↓ move · ⌘⌥1–9 turn into · / menu · \
			 right-click for block actions",
		);
		welcome.blocks.push(keys);

		let scratch_key = doc.alloc_key("p");
		let mut scratch =
			Page { key: scratch_key, title: "Scratchpad 🍊".into(), blocks: Vec::new() };
		scratch
			.blocks
			.push(Block::new(doc.alloc_key("b"), Kind::Title, "Scratchpad 🍊"));
		scratch.blocks.push(Block::new(
			doc.alloc_key("b"),
			Kind::Paragraph,
			"Loose thoughts land here.",
		));

		doc.pages = vec![welcome, scratch];
		doc
	}

	pub fn active_page(&self) -> &Page {
		&self.pages[self.active]
	}

	pub fn active_page_mut(&mut self) -> &mut Page {
		&mut self.pages[self.active]
	}

	pub fn alloc_key(&mut self, prefix: &str) -> String {
		let id = self.next_id;
		self.next_id += 1;
		format!("{prefix}{id}")
	}

	pub fn block_index(&self, key: &str) -> Option<usize> {
		self
			.active_page()
			.blocks
			.iter()
			.position(|block| block.key == key)
	}

	pub fn add_page(&mut self, title: impl Into<String>) -> usize {
		let title = title.into();
		let page_key = self.alloc_key("p");
		let title_key = self.alloc_key("b");
		let body_key = self.alloc_key("b");
		self.pages.push(Page {
			key:    page_key,
			title:  title.clone(),
			blocks: vec![
				Block::new(title_key, Kind::Title, title),
				Block::new(body_key, Kind::Paragraph, ""),
			],
		});
		self.pages.len() - 1
	}

	pub fn sync_title(&mut self) {
		if let Some(title) = self
			.active_page()
			.blocks
			.first()
			.map(|block| block.text.clone())
		{
			self.active_page_mut().title = title;
		}
	}
}

pub fn text_len(text: &str) -> i32 {
	i32::try_from(text.chars().count()).unwrap_or(i32::MAX)
}

pub fn clamp_offset(text: &str, offset: i32) -> i32 {
	offset.clamp(0, text_len(text))
}

pub fn codepoint_to_byte(text: &str, offset: i32) -> usize {
	let offset = usize::try_from(clamp_offset(text, offset)).expect("non-negative offset");
	text
		.char_indices()
		.nth(offset)
		.map_or(text.len(), |(index, _)| index)
}

pub fn numbered_labels(blocks: &[Block]) -> Vec<String> {
	let mut number = 0;
	blocks
		.iter()
		.map(|block| {
			if block.kind == Kind::Numbered {
				number += 1;
				format!("{number}.")
			} else {
				number = 0;
				String::new()
			}
		})
		.collect()
}
