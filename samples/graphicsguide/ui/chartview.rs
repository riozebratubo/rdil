//! Step 6 of docs/GRAPHICS.md: the type behind `native element ChartView` (DIL's
//! chartview.h and chartview.cpp, D80). rdilc writes ChartViewBase and the trait
//! ChartViewItem from the declaration in chartview.dil; this file is the `header
//! "chartview.h"` it names, a module of that .dil's, and draws the chart once more through
//! rdil_ui::painted::Painter -- a painter, in the item's own dp.

use super::*;
use rdil_ui::painted::{ALIGN_RIGHT, ALIGN_VCENTER, Painter, PainterPath, Pen};
use rdil_render::path::{Cap, Join};

#[derive(Default)]
pub struct ChartView {
    base: ChartViewBase,
    values: Vec<f64>,
}

impl ChartViewItem for ChartView {
    fn base(&self) -> &ChartViewBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut ChartViewBase {
        &mut self.base
    }

    fn set_values(&mut self, values: Vec<f64>) {
        self.values = values;
        self.update(); // a change made from the app's code: ask for a frame
    }

    fn paint(&mut self, p: &mut Painter<'_>) {
        let (left, top) = (30.0f32, 8.0f32);
        let w = p.width() - left - 10.0;
        let h = p.height() - top - 22.0;
        let v = &self.values;
        let n = v.len();
        if n < 2 {
            return;
        }
        let max = self.max_value();
        let x = |i: usize| left + w * i as f32 / (n - 1) as f32;
        let y = |value: f64| top + h - (value / max) as f32 * h;

        // Grid: cosmetic lines (width 0 is one device pixel), and labels.
        let grid = Pen { color: Color::rgba(58, 53, 72, 255), width: 0.0, ..Pen::default() };
        p.set_font("", 11.0);
        for k in 0..=4 {
            let gy = top + h * k as f32 / 4.0;
            p.set_pen(grid);
            p.draw_line(left, gy, left + w, gy);
            p.set_pen(Color::rgba(143, 136, 163, 255));
            p.draw_text_in(0.0, gy - 8.0, left - 6.0, 16.0, ALIGN_RIGHT | ALIGN_VCENTER, &((max * (4 - k) as f64 / 4.0) as i32).to_string());
        }

        // The area under the line: filled, not stroked.
        let mut area = PainterPath::new();
        area.move_to(x(0), top + h);
        for (i, &value) in v.iter().enumerate() {
            area.line_to(x(i), y(value));
        }
        area.line_to(x(n - 1), top + h);
        area.close_subpath();
        p.fill_path(&area, Color::rgba(165, 140, 255, 70));

        // The line, as cubics through the points: smoother than step 3's polyline.
        let mut curve = PainterPath::new();
        curve.move_to(x(0), y(v[0]));
        for i in 1..n {
            let mx = (x(i - 1) + x(i)) / 2.0;
            curve.cubic_to(mx, y(v[i - 1]), mx, y(v[i]), x(i), y(v[i]));
        }
        let pen = Pen { color: self.line_color(), width: 3.0, cap: Cap::Round, join: Join::Round, ..Pen::default() };
        p.stroke_path(&curve, &pen);

        // The dots: brush and pen, the picked one larger.
        for (i, &value) in v.iter().enumerate() {
            let on = i as i32 == self.picked();
            p.set_pen(Pen::no_pen());
            p.set_brush(if on { Color::rgba(240, 192, 90, 255) } else { self.line_color() });
            let r = if on { 7.0 } else { 4.0 };
            p.draw_ellipse(x(i), y(value), r, r);
        }
    }
}
