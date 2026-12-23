use cosmic_text::{
    Align, Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, Style, SwashCache, Weight,
};
use document::{Alignment, TextContent};
use pixels::{BufferError, PixelBuffer, Rgba8, Size};

const LINE_HEIGHT: f32 = 1.25;
const MAX_SIDE: f32 = 16_384.0;

/// Lays out and draws text with the installed fonts.
pub(crate) struct TextRenderer {
    fonts: FontSystem,
    glyphs: SwashCache,
}

impl TextRenderer {
    /// Slow, because it looks through all installed fonts.
    pub fn new() -> Self {
        Self {
            fonts: FontSystem::new(),
            glyphs: SwashCache::new(),
        }
    }

    pub fn font_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .fonts
            .db()
            .faces()
            .filter_map(|face| face.families.first().map(|(name, _)| name.clone()))
            .collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    pub fn draw(&mut self, content: &TextContent) -> Result<PixelBuffer, BufferError> {
        let size = content.size.clamp(1.0, 4096.0);
        let line_height = (size * LINE_HEIGHT).ceil();
        let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(size, line_height));
        let attributes = Attrs::new()
            .family(Family::Name(&content.font))
            .weight(if content.bold {
                Weight::BOLD
            } else {
                Weight::NORMAL
            })
            .style(if content.italic {
                Style::Italic
            } else {
                Style::Normal
            });
        let align = match content.alignment {
            Alignment::Left => Align::Left,
            Alignment::Center => Align::Center,
            Alignment::Right => Align::Right,
        };
        buffer.set_size(None, None);
        buffer.set_text(&content.text, &attributes, Shaping::Advanced, Some(align));
        buffer.shape_until_scroll(&mut self.fonts, false);
        let width = buffer
            .layout_runs()
            .map(|run| run.line_w)
            .fold(1.0, f32::max);
        // Alignment needs to know the width of the widest line.
        buffer.set_size(Some(width.ceil()), None);
        buffer.shape_until_scroll(&mut self.fonts, false);
        let lines = buffer.layout_runs().count().max(1);

        // Slanted and decorative letters reach beyond their own space.
        let margin = (size * 0.25).ceil();
        let area = Size::new(
            (width.ceil() + margin * 2.0).min(MAX_SIDE) as u32,
            (line_height * lines as f32 + margin * 2.0).min(MAX_SIDE) as u32,
        );
        let Rgba8([r, g, b, a]) = content.color;
        let mut image = PixelBuffer::filled(area, Rgba8([r, g, b, 0]))?;
        let pixels = image.pixels_mut();
        let color = Color::rgba(r, g, b, 255);
        buffer.draw(
            &mut self.fonts,
            &mut self.glyphs,
            color,
            |x, y, w, h, color| {
                for y in y..y + h as i32 {
                    for x in x..x + w as i32 {
                        let (x, y) = (x + margin as i32, y + margin as i32);
                        if x < 0 || y < 0 || x >= area.width as i32 || y >= area.height as i32 {
                            continue;
                        }
                        let pixel = &mut pixels[y as usize * area.width as usize + x as usize];
                        // Neighboring letters may overlap; the denser one wins.
                        let alpha = (u32::from(color.a()) * u32::from(a) / 255) as u8;
                        if alpha > pixel[3] {
                            // Color emoji bring their own colors.
                            *pixel = [color.r(), color.g(), color.b(), alpha];
                        }
                    }
                }
            },
        );
        Ok(image)
    }
}
