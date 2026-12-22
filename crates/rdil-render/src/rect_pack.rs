//! stb_rect_pack 1.01 re-written in Rust (DECISIONS.md D16): the skyline packer with the
//! bottom-left heuristic, as DIL's glyph atlases use it. stb's linked nodes are an arena:
//! the user's nodes, then its two extra ones (the full-width start and the sentinel), and a
//! `prev_link` (stb's `stbrp_node **`) is the link that points at a node.
//!
//! One difference, of no effect on DIL: stb sorts the rectangles with the C library's
//! qsort, which is not stable, so the order of equal-sized rectangles is the library's; here
//! the sort is stable. DIL packs one rectangle per call, where the two agree.

pub const MAXVAL: i32 = 0x7fff_ffff;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heuristic {
    /// bottom-left (stb's default)
    BlSortHeight,
    /// best fit
    BfSortHeight,
}

#[derive(Clone, Copy, Debug, Default)]
struct Node {
    x: i32,
    y: i32,
    next: Option<usize>,
}

/// A link to a node: the context's active head, or a node's `next`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Link {
    Head,
    Next(usize),
}

/// One rectangle to place: in, `w` and `h` (and `id`); out, `x`, `y` and `was_packed`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub id: i32,
    pub w: i32,
    pub h: i32,
    pub x: i32,
    pub y: i32,
    pub was_packed: i32,
}

/// stbrp_context, with its nodes: `stbrp_init_target(width, height, num_nodes)`.
#[derive(Clone, Debug)]
pub struct Context {
    width: i32,
    height: i32,
    align: i32,
    heuristic: Heuristic,
    num_nodes: i32,
    active_head: usize,
    free_head: Option<usize>,
    nodes: Vec<Node>,
}

impl Context {
    /// stbrp_init_target: `num_nodes` nodes for a `width` x `height` target.
    pub fn new(width: i32, height: i32, num_nodes: usize) -> Context {
        let mut nodes = vec![Node::default(); num_nodes + 2];
        for (i, n) in nodes.iter_mut().take(num_nodes).enumerate() {
            n.next = if i + 1 < num_nodes { Some(i + 1) } else { None };
        }
        let (e0, e1) = (num_nodes, num_nodes + 1);
        // node 0 is the full width, node 1 the sentinel
        nodes[e0] = Node { x: 0, y: 0, next: Some(e1) };
        nodes[e1] = Node { x: width, y: 1 << 30, next: None };
        let mut c = Context { width, height, align: 1, heuristic: Heuristic::BlSortHeight, num_nodes: num_nodes as i32, active_head: e0, free_head: if num_nodes > 0 { Some(0) } else { None }, nodes };
        c.setup_allow_out_of_mem(false);
        c
    }

    /// stbrp_setup_heuristic.
    pub fn setup_heuristic(&mut self, h: Heuristic) {
        self.heuristic = h;
    }

    /// stbrp_setup_allow_out_of_mem: when false the widths are quantised so the nodes are
    /// always enough.
    pub fn setup_allow_out_of_mem(&mut self, allow: bool) {
        self.align = if allow || self.num_nodes == 0 { 1 } else { (self.width + self.num_nodes - 1) / self.num_nodes };
    }

    fn get(&self, l: Link) -> Option<usize> {
        match l {
            Link::Head => Some(self.active_head),
            Link::Next(n) => self.nodes[n].next,
        }
    }

    fn set(&mut self, l: Link, to: usize) {
        match l {
            Link::Head => self.active_head = to,
            Link::Next(n) => self.nodes[n].next = Some(to),
        }
    }

    fn nx(&self, n: usize) -> usize {
        self.nodes[n].next.expect("the sentinel ends the skyline")
    }

    /// stbrp__skyline_find_min_y: the lowest y a `width` wide rectangle at x0 rests on, and
    /// the area it wastes below.
    fn find_min_y(&self, first: usize, x0: i32, width: i32) -> (i32, i32) {
        let mut node = first;
        let x1 = x0 + width;
        let (mut min_y, mut waste_area, mut visited_width) = (0i32, 0i32, 0i32);
        while self.nodes[node].x < x1 {
            let (nxn, n) = (self.nx(node), self.nodes[node]);
            if n.y > min_y {
                // raise min_y: what was visited is waste up to the new height
                waste_area += visited_width * (n.y - min_y);
                min_y = n.y;
                visited_width += if n.x < x0 { self.nodes[nxn].x - x0 } else { self.nodes[nxn].x - n.x };
            } else {
                let mut under_width = self.nodes[nxn].x - n.x;
                if under_width + visited_width > width {
                    under_width = width - visited_width;
                }
                waste_area += under_width * (min_y - n.y);
                visited_width += under_width;
            }
            node = nxn;
        }
        (min_y, waste_area)
    }

    /// stbrp__skyline_find_best_pos: (x, y, the link to the node it goes after).
    fn find_best_pos(&self, mut width: i32, height: i32) -> (i32, i32, Option<Link>) {
        let (mut best_waste, mut best_y) = (1i32 << 30, 1i32 << 30);
        let mut best: Option<Link> = None;
        width += self.align - 1;
        width -= width % self.align;
        if width > self.width || height > self.height {
            return (0, 0, None);
        }
        let mut node = self.active_head;
        let mut prev = Link::Head;
        while self.nodes[node].x + width <= self.width {
            let (y, waste) = self.find_min_y(node, self.nodes[node].x, width);
            if self.heuristic == Heuristic::BlSortHeight {
                if y < best_y {
                    best_y = y;
                    best = Some(prev);
                }
            } else if y + height <= self.height && (y < best_y || (y == best_y && waste < best_waste)) {
                best_y = y;
                best_waste = waste;
                best = Some(prev);
            }
            prev = Link::Next(node);
            node = self.nx(node);
        }
        let mut best_x = best.map_or(0, |b| self.nodes[self.get(b).expect("a node")].x);
        // best fit also tries each node's position for the right edge
        if self.heuristic == Heuristic::BfSortHeight {
            let mut tail = Some(self.active_head);
            let mut node = self.active_head;
            let mut prev = Link::Head;
            while let Some(t) = tail {
                if self.nodes[t].x >= width {
                    break;
                }
                tail = self.nodes[t].next;
            }
            while let Some(t) = tail {
                let xpos = self.nodes[t].x - width;
                while self.nodes[self.nx(node)].x <= xpos {
                    prev = Link::Next(node);
                    node = self.nx(node);
                }
                let (y, waste) = self.find_min_y(node, xpos, width);
                if y + height <= self.height && y <= best_y && (y < best_y || waste < best_waste || (waste == best_waste && xpos < best_x)) {
                    best_x = xpos;
                    best_y = y;
                    best_waste = waste;
                    best = Some(prev);
                }
                tail = self.nodes[t].next;
            }
        }
        (best_x, best_y, best)
    }

    /// stbrp__skyline_pack_rectangle: Some((x, y)), or None when it does not fit.
    fn pack_rectangle(&mut self, width: i32, height: i32) -> Option<(i32, i32)> {
        let (x, y, link) = self.find_best_pos(width, height);
        let link = link?;
        if y + height > self.height {
            return None;
        }
        let node = self.free_head?;
        self.nodes[node].x = x;
        self.nodes[node].y = y + height;
        self.free_head = self.nodes[node].next;
        // the new node goes in at the link; `cur` is what needs stitching back after it
        let mut cur = self.get(link).expect("a node");
        if self.nodes[cur].x < x {
            // keep the one there, and start with the next
            let next = self.nx(cur);
            self.nodes[cur].next = Some(node);
            cur = next;
        } else {
            self.set(link, node);
        }
        // free the nodes it covers
        while let Some(next) = self.nodes[cur].next {
            if self.nodes[next].x > x + width {
                break;
            }
            self.nodes[cur].next = self.free_head;
            self.free_head = Some(cur);
            cur = next;
        }
        self.nodes[node].next = Some(cur);
        if self.nodes[cur].x < x + width {
            self.nodes[cur].x = x + width;
        }
        Some((x, y))
    }

    /// stbrp_pack_rects: places each rectangle (tallest first); true when all fit. A
    /// rectangle that does not fit gets x = y = MAXVAL and was_packed = 0.
    pub fn pack_rects(&mut self, rects: &mut [Rect]) -> bool {
        for (i, r) in rects.iter_mut().enumerate() {
            r.was_packed = i as i32;
        }
        // tallest first, then widest (stb: qsort, see the module's note)
        rects.sort_by(|p, q| q.h.cmp(&p.h).then(q.w.cmp(&p.w)));
        for r in rects.iter_mut() {
            if r.w == 0 || r.h == 0 {
                r.x = 0;
                r.y = 0;
            } else if let Some((x, y)) = self.pack_rectangle(r.w, r.h) {
                r.x = x;
                r.y = y;
            } else {
                r.x = MAXVAL;
                r.y = MAXVAL;
            }
        }
        rects.sort_by_key(|r| r.was_packed);
        let mut all = true;
        for r in rects.iter_mut() {
            r.was_packed = !(r.x == MAXVAL && r.y == MAXVAL) as i32;
            if r.was_packed == 0 {
                all = false;
            }
        }
        all
    }
}
