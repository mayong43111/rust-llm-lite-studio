use eframe::egui::*;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

pub fn bold_family() -> FontFamily {
    FontFamily::Name("bold".into())
}

#[cfg(test)]
#[test]
fn chinese_strong_uses_bold_font_and_code_is_literal() {
    let ctx = Context::default();
    let mut fonts = FontDefinitions::default();
    fonts.families.insert(
        bold_family(),
        fonts.families[&FontFamily::Proportional].clone(),
    );
    ctx.set_fonts(fonts);
    let frame = ctx.run(RawInput::default(), |ctx| {
        CentralPanel::default().show(ctx, |ui| {
            show(
                ui,
                "**宗教或文化**：示例\n\n`**原文**`\n\n|A|B|\n|---|---|\n|甲|乙|",
            );
        });
    });
    let spans: Vec<_> = frame
        .shapes
        .iter()
        .filter_map(|shape| {
            if let Shape::Text(t) = &shape.shape {
                Some((
                    t.galley.text(),
                    t.galley.job.sections[0].format.font_id.family.clone(),
                ))
            } else {
                None
            }
        })
        .collect();
    assert!(spans.contains(&("宗教或文化", bold_family())), "{spans:?}");
    assert!(spans.iter().any(|(s, _)| *s == "**原文**"));
    assert!(spans.iter().any(|(s, _)| *s == "乙"));
}

#[derive(Default)]
struct Style {
    strong: bool,
    italic: bool,
    strike: bool,
    heading: Option<u8>,
    link: Option<String>,
}

impl Style {
    fn text(&self, value: &str) -> RichText {
        let mut text = RichText::new(value).size(match self.heading {
            Some(1) => 23.,
            Some(2) => 21.,
            Some(_) => 18.,
            None => 16.,
        });
        if self.strong || self.heading.is_some() {
            text = text.family(bold_family());
        }
        if self.italic {
            text = text.italics();
        }
        if self.strike {
            text = text.strikethrough();
        }
        text
    }
}

type Line = Vec<(RichText, Option<String>)>;

fn flush(ui: &mut Ui, line: &mut Line) {
    if line.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(0., 2.);
        for (text, link) in line.drain(..) {
            if let Some(url) = link {
                ui.hyperlink_to(text.color(crate::ui::GREEN).underline(), &url)
                    .on_hover_text(url);
            } else {
                ui.add(Label::new(text).wrap().selectable(true));
            }
        }
    });
}

fn table(ui: &mut Ui, rows: &[Vec<String>]) {
    let cols = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
    let width = (ui.available_width() / cols as f32 - 12.).max(90.);
    ScrollArea::horizontal()
        .id_salt(ui.next_auto_id())
        .show(ui, |ui| {
            Grid::new(ui.next_auto_id())
                .striped(true)
                .max_col_width(width)
                .spacing(vec2(12., 8.))
                .show(ui, |ui| {
                    for (i, row) in rows.iter().enumerate() {
                        for cell in row {
                            let text = if i == 0 {
                                RichText::new(cell).family(bold_family())
                            } else {
                                RichText::new(cell)
                            };
                            ui.add(Label::new(text).wrap().selectable(true));
                        }
                        ui.end_row();
                    }
                });
        });
}

pub fn show(ui: &mut Ui, source: &str) {
    let mut style = Style::default();
    let mut line = Line::new();
    let mut lists = Vec::new();
    let mut code = String::new();
    let mut in_code = false;
    let mut rows: Vec<Vec<String>> = vec![];
    for event in Parser::new_ext(
        source,
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH,
    ) {
        match event {
            Event::Start(Tag::Table(_)) => flush(ui, &mut line),
            Event::Start(Tag::TableHead | Tag::TableRow) => rows.push(vec![]),
            Event::Start(Tag::TableCell) => rows.last_mut().unwrap().push(String::new()),
            Event::End(TagEnd::Table) => {
                table(ui, &rows);
                rows.clear();
            }
            Event::Text(t) | Event::Code(t) if !rows.is_empty() => {
                if let Some(cell) = rows.last_mut().and_then(|r| r.last_mut()) {
                    cell.push_str(&t);
                }
            }
            _ if !rows.is_empty() => {}
            Event::Start(Tag::CodeBlock(_)) => {
                flush(ui, &mut line);
                in_code = true;
            }
            Event::End(TagEnd::CodeBlock) => {
                Frame::new()
                    .fill(crate::ui::PAPER)
                    .corner_radius(8)
                    .inner_margin(10)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ScrollArea::horizontal()
                            .id_salt(ui.next_auto_id())
                            .show(ui, |ui| {
                                ui.add(
                                    Label::new(
                                        RichText::new(code.trim_end_matches('\n')).monospace(),
                                    )
                                    .extend()
                                    .selectable(true),
                                );
                            });
                    });
                in_code = false;
                code.clear();
            }
            Event::Text(t) if in_code => code.push_str(&t),
            Event::Start(Tag::Heading { level, .. }) => style.heading = Some(level as u8),
            Event::End(TagEnd::Heading(_)) => {
                flush(ui, &mut line);
                style.heading = None;
            }
            Event::Start(Tag::Strong) => style.strong = true,
            Event::End(TagEnd::Strong) => style.strong = false,
            Event::Start(Tag::Emphasis) => style.italic = true,
            Event::End(TagEnd::Emphasis) => style.italic = false,
            Event::Start(Tag::Strikethrough) => style.strike = true,
            Event::End(TagEnd::Strikethrough) => style.strike = false,
            Event::Start(Tag::Link { dest_url, .. }) => {
                style.link = url::Url::parse(&dest_url)
                    .ok()
                    .filter(|url| matches!(url.scheme(), "http" | "https"))
                    .map(Into::into);
            }
            Event::End(TagEnd::Link) => style.link = None,
            Event::Start(Tag::List(start)) => {
                flush(ui, &mut line);
                lists.push(start);
            }
            Event::End(TagEnd::List(_)) => {
                lists.pop();
            }
            Event::Start(Tag::Item) => {
                flush(ui, &mut line);
                let indent = "    ".repeat(lists.len().saturating_sub(1));
                let marker = if let Some(Some(n)) = lists.last_mut() {
                    let value = format!("{n}.");
                    *n += 1;
                    value
                } else {
                    "•".into()
                };
                line.push((style.text(&format!("{indent}{marker}  ")), None));
            }
            Event::End(TagEnd::Item | TagEnd::Paragraph) | Event::SoftBreak | Event::HardBreak => {
                flush(ui, &mut line)
            }
            Event::Rule => {
                flush(ui, &mut line);
                ui.separator();
            }
            Event::Text(t) | Event::InlineHtml(t) | Event::Html(t) => {
                line.push((style.text(&t), style.link.clone()))
            }
            Event::Code(t) => line.push((RichText::new(t.as_ref()).code(), style.link.clone())),
            _ => {}
        }
    }
    flush(ui, &mut line);
}
