//! The dashboard's character grid for one frame: a character and a colour per
//! cell, the few characters placed off the grid (the gauges' beads), the
//! tinted row backgrounds, and where each waiting app's row is (for the cursor).

pub type Rgb = [f64; 3];

/// A waiting app's row, in cells
pub struct Hit {
    pub source: String,
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

pub struct Grid {
    pub cols: i32,
    pub rows: i32,
    /// '\0': nothing in the cell
    pub chr: Vec<char>,
    pub col: Vec<Rgb>,
    /// row backgrounds: x, y, width in cells, colour, alpha
    pub rects: Vec<(i32, i32, i32, Rgb, f64)>,
    /// characters at their true place: x, y (CSS px, the ink's centre), the character, its colour
    pub free: Vec<(f64, f64, char, Rgb)>,
    pub hits: Vec<Hit>,
    /// everything brighter for a moment after a flash
    pub gain: f64,
}

impl Grid {
    pub fn new(cols: i32, rows: i32) -> Grid {
        let n = (cols.max(0) * rows.max(0)) as usize;
        Grid { cols, rows, chr: vec!['\0'; n], col: vec![[0.0; 3]; n], rects: Vec::new(), free: Vec::new(), hits: Vec::new(), gain: 1.0 }
    }

    pub fn clear(&mut self) {
        self.chr.fill('\0');
        self.rects.clear();
        self.free.clear();
        self.hits.clear();
    }

    fn index(&self, x: i32, y: i32) -> Option<usize> {
        (x >= 0 && y >= 0 && x < self.cols && y < self.rows).then(|| (y * self.cols + x) as usize)
    }

    pub fn get(&self, x: i32, y: i32) -> char {
        self.index(x, y).map_or('\0', |i| self.chr[i])
    }

    pub fn put(&mut self, x: i32, y: i32, c: char, col: Rgb, lv: f64) {
        if c == ' ' {
            return;
        }
        if let Some(i) = self.index(x, y) {
            let k = lv * self.gain;
            self.chr[i] = c;
            self.col[i] = [col[0] * k, col[1] * k, col[2] * k];
        }
    }

    pub fn text(&mut self, x: i32, y: i32, s: &str, col: Rgb, lv: f64) {
        for (i, c) in s.chars().enumerate() {
            self.put(x + i as i32, y, c, col, lv);
        }
    }

    /// Text ending just before column x
    pub fn rtext(&mut self, x: i32, y: i32, s: &str, col: Rgb, lv: f64) {
        self.text(x - s.chars().count() as i32, y, s, col, lv);
    }

    /// Text whose spaces clear what's under them (a title on a frame)
    pub fn label(&mut self, x: i32, y: i32, s: &str, col: Rgb, lv: f64) {
        for (i, c) in s.chars().enumerate() {
            let x = x + i as i32;
            if c == ' ' {
                if let Some(k) = self.index(x, y) {
                    self.chr[k] = '\0';
                }
            } else {
                self.put(x, y, c, col, lv);
            }
        }
    }

    pub fn bg(&mut self, x: i32, y: i32, w: i32, col: Rgb, a: f64) {
        self.rects.push((x, y, w, col, a));
    }

    pub fn free(&mut self, x: f64, y: f64, c: char, col: Rgb, lv: f64) {
        let k = lv * self.gain;
        self.free.push((x, y, c, [col[0] * k, col[1] * k, col[2] * k]));
    }

    /// Brighten what's drawn in a box by k, a little towards a colour
    pub fn lift(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, k: f64, toward: Option<Rgb>) {
        for y in y0.max(0)..=y1.min(self.rows - 1) {
            for x in x0.max(0)..=x1.min(self.cols - 1) {
                let i = (y * self.cols + x) as usize;
                if self.chr[i] == '\0' {
                    continue;
                }
                for c in 0..3 {
                    self.col[i][c] = self.col[i][c] * (1.0 + k) + toward.map_or(0.0, |t| t[c] * 0.12 * k);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_clears_under_its_spaces_and_text_stays_on_the_grid() {
        let mut g = Grid::new(10, 2);
        g.text(0, 0, "----------", [1.0; 3], 1.0);
        g.label(2, 0, " ab ", [1.0; 3], 1.0);
        assert_eq!(g.get(2, 0), '\0');
        assert_eq!(g.get(3, 0), 'a');
        g.text(8, 1, "xyz", [1.0; 3], 1.0);
        assert_eq!(g.get(9, 1), 'y');
    }
}
