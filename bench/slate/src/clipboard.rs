use crate::{
	kind::Kind,
	model::{Block, codepoint_to_byte},
};

pub trait Clipboard: std::fmt::Debug {
	fn get(&mut self) -> Option<String>;
	fn set(&mut self, text: &str) -> bool;
}

#[derive(Debug, Default)]
pub struct MemoryClipboard {
	pub text: Option<String>,
}

impl MemoryClipboard {
	pub fn with_text(text: impl Into<String>) -> Self {
		Self { text: Some(text.into()) }
	}
}

impl Clipboard for MemoryClipboard {
	fn get(&mut self) -> Option<String> {
		self.text.clone()
	}

	fn set(&mut self, text: &str) -> bool {
		self.text = Some(text.to_owned());
		true
	}
}

#[derive(Default)]
pub struct NativeClipboard(slab_native::input::Clipboard);

impl std::fmt::Debug for NativeClipboard {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		f.write_str("NativeClipboard")
	}
}

impl Clipboard for NativeClipboard {
	fn get(&mut self) -> Option<String> {
		self.0.read()
	}

	fn set(&mut self, text: &str) -> bool {
		self.0.write(text)
	}
}

pub fn markdown_line(block: &Block, text: &str) -> String {
	match block.kind {
		Kind::Title | Kind::H1 => format!("# {text}"),
		Kind::H2 => format!("## {text}"),
		Kind::H3 => format!("### {text}"),
		Kind::Bullet => format!("- {text}"),
		Kind::Numbered => format!("1. {text}"),
		Kind::Todo => format!("[{}] {text}", if block.checked { "x" } else { " " }),
		Kind::Quote => format!("> {text}"),
		Kind::Code => format!("```\n{text}\n```"),
		Kind::Divider => "---".to_owned(),
		Kind::Paragraph => text.to_owned(),
	}
}

pub fn markdown_range(
	blocks: &[Block],
	start: usize,
	start_offset: i32,
	end: usize,
	end_offset: i32,
) -> String {
	let mut output = String::new();
	let mut number = 0;
	for (relative, block) in blocks[start..=end].iter().enumerate() {
		let index = start + relative;
		let lo = if index == start {
			codepoint_to_byte(&block.text, start_offset)
		} else {
			0
		};
		let hi = if index == end {
			codepoint_to_byte(&block.text, end_offset)
		} else {
			block.text.len()
		};
		number = if block.kind == Kind::Numbered {
			number + 1
		} else {
			0
		};
		let text = &block.text[lo.min(hi)..hi];
		let line = if block.kind == Kind::Numbered {
			format!("{number}. {text}")
		} else {
			markdown_line(block, text)
		};
		output.push_str(&line);
		output.push('\n');
	}
	output
}

pub fn parse_markdown(text: &str) -> Vec<(Kind, bool, String)> {
	let mut out = Vec::new();
	let mut lines = text.lines();
	while let Some(line) = lines.next() {
		if line.trim_start().starts_with("```") {
			let mut code = Vec::new();
			for inner in lines.by_ref() {
				if inner.trim_start().starts_with("```") {
					break;
				}
				code.push(inner);
			}
			out.push((Kind::Code, false, code.join("\n")));
			continue;
		}
		let (kind, checked, body) = if let Some(rest) = line.strip_prefix("### ") {
			(Kind::H3, false, rest)
		} else if let Some(rest) = line.strip_prefix("## ") {
			(Kind::H2, false, rest)
		} else if let Some(rest) = line.strip_prefix("# ") {
			(Kind::H1, false, rest)
		} else if let Some(rest) = line
			.strip_prefix("[x] ")
			.or_else(|| line.strip_prefix("[X] "))
			.or_else(|| line.strip_prefix("- [x] "))
			.or_else(|| line.strip_prefix("- [X] "))
		{
			(Kind::Todo, true, rest)
		} else if let Some(rest) = line
			.strip_prefix("[ ] ")
			.or_else(|| line.strip_prefix("- [ ] "))
		{
			(Kind::Todo, false, rest)
		} else if let Some(rest) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
			(Kind::Bullet, false, rest)
		} else if let Some(rest) = line.strip_prefix("> ") {
			(Kind::Quote, false, rest)
		} else if let Some(rest) = line.strip_prefix("1. ") {
			(Kind::Numbered, false, rest)
		} else if matches!(line.trim(), "---" | "***") {
			(Kind::Divider, false, "")
		} else {
			(Kind::Paragraph, false, line)
		};
		out.push((kind, checked, body.to_owned()));
	}
	out
}
