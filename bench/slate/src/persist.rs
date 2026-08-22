use std::{
	fs, io,
	path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use slab_kernel::{
	edit::{STYLE_BOLD, STYLE_CODE, STYLE_ITALIC, STYLE_STRIKE, STYLE_UNDERLINE},
	frame::{FieldRun, FieldRuns},
};

use crate::{
	kind::Kind,
	model::{Block, Doc, Page},
};

/// Current on-disk schema; older files reseed rather than migrate.
const SCHEMA_VERSION: u32 = 2;

#[derive(Serialize, Deserialize)]
struct SavedDoc {
	#[serde(default)]
	version:      u32,
	pages:        Vec<SavedPage>,
	active:       usize,
	next_id:      u64,
	#[serde(default = "default_true")]
	sidebar_open: bool,
}

#[derive(Serialize, Deserialize)]
struct SavedPage {
	id:     u64,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	key:    Option<String>,
	blocks: Vec<SavedBlock>,
}

#[derive(Serialize, Deserialize)]
struct SavedBlock {
	#[serde(default, skip_serializing_if = "Option::is_none")]
	key:       Option<String>,
	kind:      String,
	checked:   bool,
	text:      String,
	#[serde(default)]
	bold:      Vec<[i32; 2]>,
	#[serde(default)]
	italic:    Vec<[i32; 2]>,
	#[serde(default)]
	code:      Vec<[i32; 2]>,
	#[serde(default)]
	underline: Vec<[i32; 2]>,
	#[serde(default)]
	strike:    Vec<[i32; 2]>,
}

const fn default_true() -> bool {
	true
}

pub fn default_path() -> Option<PathBuf> {
	std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share/slate-slab/doc.json"))
}

pub fn save(path: &Path, doc: &Doc) -> io::Result<()> {
	if let Some(parent) = path.parent() {
		fs::create_dir_all(parent)?;
	}
	let saved = SavedDoc {
		version:      SCHEMA_VERSION,
		pages:        doc.pages.iter().map(save_page).collect(),
		active:       doc.active,
		next_id:      doc.next_id,
		sidebar_open: doc.sidebar_open,
	};
	let bytes = serde_json::to_vec_pretty(&saved).map_err(io::Error::other)?;
	let temporary = path.with_extension("json.tmp");
	fs::write(&temporary, bytes)?;
	fs::rename(temporary, path)
}

pub fn load(path: &Path) -> io::Result<Doc> {
	let saved: SavedDoc = serde_json::from_slice(&fs::read(path)?).map_err(io::Error::other)?;
	if saved.version != SCHEMA_VERSION {
		return Err(io::Error::new(
			io::ErrorKind::InvalidData,
			format!("schema version {} != {SCHEMA_VERSION}", saved.version),
		));
	}
	if saved.pages.is_empty() || saved.active >= saved.pages.len() {
		return Err(io::Error::new(io::ErrorKind::InvalidData, "document has no active page"));
	}
	let mut next_id = saved.next_id;
	let pages = saved
		.pages
		.into_iter()
		.map(|page| load_page(page, &mut next_id))
		.collect::<io::Result<Vec<_>>>()?;
	let floor = pages
		.iter()
		.flat_map(|page| std::iter::once(&page.key).chain(page.blocks.iter().map(|block| &block.key)))
		.map(|key| numeric_id(key))
		.max()
		.unwrap_or(0)
		.saturating_add(1);
	next_id = next_id.max(floor);
	Ok(Doc { pages, active: saved.active, next_id, sidebar_open: saved.sidebar_open })
}

fn save_page(page: &Page) -> SavedPage {
	SavedPage {
		id:     numeric_id(&page.key),
		key:    Some(page.key.clone()),
		blocks: page.blocks.iter().map(save_block).collect(),
	}
}

fn numeric_id(key: &str) -> u64 {
	key.chars()
		.skip_while(|ch| !ch.is_ascii_digit())
		.take_while(char::is_ascii_digit)
		.collect::<String>()
		.parse()
		.unwrap_or(0)
}

fn save_block(block: &Block) -> SavedBlock {
	SavedBlock {
		key:       Some(block.key.clone()),
		kind:      kind_name(block.kind).into(),
		checked:   block.checked,
		text:      block.text.clone(),
		bold:      ranges(&block.text, &block.runs, STYLE_BOLD),
		italic:    ranges(&block.text, &block.runs, STYLE_ITALIC),
		code:      ranges(&block.text, &block.runs, STYLE_CODE),
		underline: ranges(&block.text, &block.runs, STYLE_UNDERLINE),
		strike:    ranges(&block.text, &block.runs, STYLE_STRIKE),
	}
}

fn ranges(text: &str, runs: &FieldRuns, style: u32) -> Vec<[i32; 2]> {
	runs
		.runs
		.iter()
		.filter(|run| run.style == style)
		.map(|run| [codepoint_to_byte(text, run.start), codepoint_to_byte(text, run.end)])
		.collect()
}

fn codepoint_to_byte(text: &str, offset: i32) -> i32 {
	let offset = usize::try_from(offset.max(0)).unwrap_or(usize::MAX);
	let byte = text
		.char_indices()
		.nth(offset)
		.map_or(text.len(), |(index, _)| index);
	i32::try_from(byte).unwrap_or(i32::MAX)
}

fn byte_to_codepoint(text: &str, offset: i32) -> Option<i32> {
	let byte = usize::try_from(offset).ok()?;
	if byte > text.len() || !text.is_char_boundary(byte) {
		return None;
	}
	i32::try_from(text[..byte].chars().count()).ok()
}

fn load_page(page: SavedPage, next_id: &mut u64) -> io::Result<Page> {
	let key = page.key.unwrap_or_else(|| format!("p{}", page.id));
	let blocks = page
		.blocks
		.into_iter()
		.map(|block| load_block(block, next_id))
		.collect::<io::Result<Vec<_>>>()?;
	let title = blocks
		.first()
		.map_or_else(String::new, |block| block.text.clone());
	Ok(Page { key, title, blocks })
}

fn load_block(saved: SavedBlock, next_id: &mut u64) -> io::Result<Block> {
	let key = saved.key.unwrap_or_else(|| {
		let key = format!("b{next_id}");
		*next_id = next_id.saturating_add(1);
		key
	});
	let kind = parse_kind(&saved.kind).ok_or_else(|| {
		io::Error::new(io::ErrorKind::InvalidData, format!("unknown block kind {}", saved.kind))
	})?;
	let mut runs = Vec::new();
	for (style, ranges) in [
		(STYLE_BOLD, saved.bold),
		(STYLE_ITALIC, saved.italic),
		(STYLE_CODE, saved.code),
		(STYLE_UNDERLINE, saved.underline),
		(STYLE_STRIKE, saved.strike),
	] {
		for range in ranges {
			if range[0] < 0 || range[0] >= range[1] {
				continue;
			}
			let (Some(start), Some(end)) =
				(byte_to_codepoint(&saved.text, range[0]), byte_to_codepoint(&saved.text, range[1]))
			else {
				return Err(io::Error::new(
					io::ErrorKind::InvalidData,
					"style range is not on UTF-8 boundaries",
				));
			};
			runs.push(FieldRun { style, start, end });
		}
	}
	runs.sort_unstable_by_key(|run| (run.style, run.start, run.end));
	Ok(Block {
		key,
		kind,
		checked: saved.checked,
		text: saved.text,
		runs: FieldRuns { revision: 0, runs },
	})
}

fn kind_name(kind: Kind) -> &'static str {
	match kind {
		Kind::Title => "Title",
		Kind::Paragraph => "Paragraph",
		Kind::H1 => "Heading1",
		Kind::H2 => "Heading2",
		Kind::H3 => "Heading3",
		Kind::Bullet => "Bullet",
		Kind::Numbered => "Numbered",
		Kind::Todo => "Todo",
		Kind::Quote => "Quote",
		Kind::Code => "Code",
		Kind::Divider => "Divider",
	}
}

fn parse_kind(name: &str) -> Option<Kind> {
	Some(match name {
		"Title" | "title" => Kind::Title,
		"Paragraph" | "paragraph" => Kind::Paragraph,
		"Heading1" | "h1" => Kind::H1,
		"Heading2" | "h2" => Kind::H2,
		"Heading3" | "h3" => Kind::H3,
		"Bullet" | "bullet" => Kind::Bullet,
		"Numbered" | "numbered" => Kind::Numbered,
		"Todo" | "todo" => Kind::Todo,
		"Quote" | "quote" => Kind::Quote,
		"Code" | "code" => Kind::Code,
		"Divider" | "divider" => Kind::Divider,
		_ => return None,
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn stale_schema_version_reseeds() {
		let path = std::env::temp_dir().join(format!("slate-persist-{}.json", std::process::id()));
		let legacy = r#"{"pages":[{"id":1,"blocks":[]}],"active":0,"next_id":2,"sidebar_open":true}"#;
		fs::write(&path, legacy).expect("write legacy doc");
		let err = load(&path).expect_err("versionless file is stale");
		assert!(err.to_string().contains("schema version"), "error names the cause: {err}");
		let _ = fs::remove_file(&path);
	}

	#[test]
	fn current_schema_round_trips() {
		let path = std::env::temp_dir().join(format!("slate-persist-rt-{}.json", std::process::id()));
		let doc = Doc::seeded();
		save(&path, &doc).expect("save seed");
		let loaded = load(&path).expect("load seed");
		assert_eq!(loaded.pages.len(), doc.pages.len());
		assert_eq!(loaded.pages[0].blocks.len(), doc.pages[0].blocks.len());
		let first = &loaded.pages[0].blocks[1];
		assert!(!first.runs.runs.is_empty(), "rich runs survive the round trip");
		let _ = fs::remove_file(&path);
	}
}
