use slab_kernel::frame::ParamValue;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
	Title,
	Paragraph,
	H1,
	H2,
	H3,
	Bullet,
	Numbered,
	Todo,
	Quote,
	Code,
	Divider,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayProps {
	pub size:          f64,
	pub weight:        f64,
	pub leading:       f64,
	pub tracking:      f64,
	pub family:        &'static str,
	pub color:         u32,
	pub margin_top:    f64,
	pub margin_bottom: f64,
	pub is_bullet:     bool,
	pub is_numbered:   bool,
	pub is_todo:       bool,
	pub is_quote:      bool,
	pub is_code:       bool,
	pub is_divider:    bool,
}

impl Kind {
	pub fn display_props(self) -> DisplayProps {
		let (size, weight, line_height, tracking, family, color) = match self {
			Self::Title => (40.0, 800.0, 50.0, -0.016, "Inter", 0xf5f5f6ff),
			Self::H1 => (30.0, 700.0, 39.0, -0.012, "Inter", 0xf5f5f6ff),
			Self::H2 => (24.0, 700.0, 31.0, -0.008, "Inter", 0xf5f5f6ff),
			Self::H3 => (20.0, 700.0, 26.0, 0.0, "Inter", 0xf5f5f6ff),
			Self::Code => (13.5, 400.0, 21.5, 0.0, "Berkeley Mono", 0xf5f5f6ff),
			Self::Divider => (16.0, 400.0, 18.0, 0.0, "Inter", 0xa1a1aaff),
			Self::Quote => (16.0, 400.0, 26.0, 0.0, "Inter", 0xf5f5f6ff),
			Self::Paragraph | Self::Bullet | Self::Numbered | Self::Todo => {
				(16.0, 400.0, 26.0, 0.0, "Inter", 0xc7c7ccff)
			},
		};
		// Per-kind vertical margins, verbatim from the original theme.rs.
		let (margin_top, margin_bottom) = match self {
			Self::Title => (0.0, 10.0),
			Self::H1 => (28.0, 6.0),
			Self::H2 => (20.0, 4.0),
			Self::H3 => (14.0, 3.0),
			Self::Quote | Self::Divider => (6.0, 6.0),
			Self::Code => (8.0, 8.0),
			Self::Paragraph | Self::Bullet | Self::Numbered | Self::Todo => (2.5, 2.5),
		};
		DisplayProps {
			size,
			weight,
			leading: line_height / size,
			tracking,
			family,
			color,
			margin_top,
			margin_bottom,
			is_bullet: self == Self::Bullet,
			is_numbered: self == Self::Numbered,
			is_todo: self == Self::Todo,
			is_quote: self == Self::Quote,
			is_code: self == Self::Code,
			is_divider: self == Self::Divider,
		}
	}

	pub fn continues(self) -> bool {
		matches!(self, Self::Bullet | Self::Numbered | Self::Todo)
	}

	pub fn next_after_split(self) -> Self {
		if self.continues() {
			self
		} else {
			Self::Paragraph
		}
	}
}

pub fn kind_for_prefix(prefix: &str) -> Option<Kind> {
	Some(match prefix {
		"#" => Kind::H1,
		"##" => Kind::H2,
		"###" => Kind::H3,
		"-" | "*" => Kind::Bullet,
		"1." | "1)" => Kind::Numbered,
		"[]" | "[ ]" => Kind::Todo,
		">" => Kind::Quote,
		_ => return None,
	})
}

pub(crate) fn text(value: &str) -> ParamValue {
	ParamValue::Text(value.into())
}

pub(crate) fn number(value: f64) -> ParamValue {
	ParamValue::Num(value)
}

pub(crate) fn boolean(value: bool) -> ParamValue {
	ParamValue::Bool(value)
}

pub(crate) fn color(value: u32) -> ParamValue {
	ParamValue::Color(value)
}
