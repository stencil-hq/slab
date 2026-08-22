use crate::kind::Kind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlashItem {
	pub key:   &'static str,
	pub label: &'static str,
	pub kind:  Kind,
}

pub const SLASH_ITEMS: [SlashItem; 11] = [
	SlashItem { key: "title", label: "Title", kind: Kind::Title },
	SlashItem { key: "h1", label: "Heading 1", kind: Kind::H1 },
	SlashItem { key: "h2", label: "Heading 2", kind: Kind::H2 },
	SlashItem { key: "h3", label: "Heading 3", kind: Kind::H3 },
	SlashItem { key: "bullet", label: "Bullet", kind: Kind::Bullet },
	SlashItem { key: "numbered", label: "Numbered", kind: Kind::Numbered },
	SlashItem { key: "todo", label: "Todo", kind: Kind::Todo },
	SlashItem { key: "quote", label: "Quote", kind: Kind::Quote },
	SlashItem { key: "code", label: "Code", kind: Kind::Code },
	SlashItem { key: "divider", label: "Divider", kind: Kind::Divider },
	SlashItem { key: "paragraph", label: "Paragraph", kind: Kind::Paragraph },
];

#[derive(Clone, Debug, Default)]
pub struct MenuState {
	pub slash_open:    bool,
	pub slash_anchor:  String,
	pub slash_block:   String,
	pub slash_filter:  String,
	pub slash_items:   Vec<SlashItem>,
	pub turn_into:     bool,
	pub ctx_open:      bool,
	pub ctx_anchor:    String,
	pub ctx_block:     String,
	pub dragged:       Option<String>,
	pub drag_over_key: String,
}

impl MenuState {
	pub fn open_slash(&mut self, block: &str, anchor: String, filter: &str, turn_into: bool) {
		self.slash_open = true;
		self.slash_block.clear();
		self.slash_block.push_str(block);
		self.slash_anchor = anchor;
		self.slash_filter.clear();
		self.slash_filter.push_str(filter);
		self.turn_into = turn_into;
		self.filter_items();
	}

	pub fn update_filter(&mut self, filter: &str) {
		self.slash_filter.clear();
		self.slash_filter.push_str(filter);
		self.filter_items();
	}

	fn filter_items(&mut self) {
		let query = self.slash_filter.trim().to_ascii_lowercase();
		self.slash_items = SLASH_ITEMS
			.iter()
			.copied()
			.filter(|item| query.is_empty() || item.label.to_ascii_lowercase().contains(&query))
			.collect();
	}

	pub fn close_slash(&mut self) {
		self.slash_open = false;
		self.turn_into = false;
	}

	pub fn close_context(&mut self) {
		self.ctx_open = false;
	}
}
