//! Spatial canvas state, camera math, connection routing and minimap geometry.

use std::collections::BTreeMap;

use rune::{Color, LineCap, Path, Shape};

use crate::model::{CanvasNode, NoteId};

pub type ScreenEdge = ([f32; 2], [f32; 2], [f32; 2], [f32; 2]);

#[derive(Clone, Copy, Debug)]
pub struct MinimapColors {
    pub card: Color,
    pub active: Color,
    pub frame: Color,
}

pub const MIN_ZOOM: f32 = 0.25;
pub const MAX_ZOOM: f32 = 2.0;
pub const GRID: f32 = 16.0;
pub const WORLD_SIZE: f32 = 24_000.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub zoom: f32,
    pub pan: [f32; 2],
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan: [48.0, 48.0],
        }
    }
}

impl Camera {
    pub fn world_to_screen(&self, point: [f32; 2]) -> [f32; 2] {
        [
            point[0] * self.zoom + self.pan[0],
            point[1] * self.zoom + self.pan[1],
        ]
    }

    pub fn screen_to_world(&self, point: [f32; 2]) -> [f32; 2] {
        [
            (point[0] - self.pan[0]) / self.zoom,
            (point[1] - self.pan[1]) / self.zoom,
        ]
    }

    pub fn node_screen_rect(&self, node: &CanvasNode) -> [f32; 4] {
        let at = self.world_to_screen([node.x, node.y]);
        [
            at[0],
            at[1],
            node.width * self.zoom,
            node.effective_height() * self.zoom,
        ]
    }

    pub fn pan_by(&mut self, dx: f32, dy: f32) {
        self.pan[0] += dx;
        self.pan[1] += dy;
    }

    pub fn zoom_at(&mut self, factor: f32, at: [f32; 2]) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let next = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let world = self.screen_to_world(at);
        self.zoom = next;
        self.pan = [at[0] - world[0] * next, at[1] - world[1] * next];
    }

    pub fn reset_100(&mut self, viewport: [f32; 2]) {
        let center = self.screen_to_world([viewport[0] * 0.5, viewport[1] * 0.5]);
        self.zoom = 1.0;
        self.pan = [viewport[0] * 0.5 - center[0], viewport[1] * 0.5 - center[1]];
    }

    pub fn fit(&mut self, nodes: &BTreeMap<String, CanvasNode>, viewport: [f32; 2]) {
        if nodes.is_empty() || viewport[0] <= 1.0 || viewport[1] <= 1.0 {
            self.zoom = 1.0;
            self.pan = [48.0, 48.0];
            return;
        }
        let mut min = [f32::INFINITY; 2];
        let mut max = [f32::NEG_INFINITY; 2];
        for node in nodes.values() {
            min[0] = min[0].min(node.x);
            min[1] = min[1].min(node.y);
            max[0] = max[0].max(node.x + node.width);
            max[1] = max[1].max(node.y + node.effective_height());
        }
        let size = [(max[0] - min[0]).max(1.0), (max[1] - min[1]).max(1.0)];
        let padding = 80.0;
        let fit =
            ((viewport[0] - padding * 2.0) / size[0]).min((viewport[1] - padding * 2.0) / size[1]);
        self.zoom = fit.clamp(MIN_ZOOM, 1.0);
        self.pan = [
            (viewport[0] - size[0] * self.zoom) * 0.5 - min[0] * self.zoom,
            (viewport[1] - size[1] * self.zoom) * 0.5 - min[1] * self.zoom,
        ];
    }

    pub fn center_on(&mut self, node: &CanvasNode, viewport: [f32; 2]) {
        self.pan = [
            viewport[0] * 0.5 - (node.x + node.width * 0.5) * self.zoom,
            viewport[1] * 0.5 - (node.y + node.effective_height() * 0.5) * self.zoom,
        ];
    }
}

#[derive(Clone, Debug)]
pub struct CardDrag {
    pub id: NoteId,
    pub start_x: f32,
    pub start_y: f32,
}

#[derive(Clone, Debug)]
pub struct CardResize {
    pub id: NoteId,
    pub start_w: f32,
    pub start_h: f32,
}

pub struct CanvasState {
    pub camera: Camera,
    pub z: Vec<NoteId>,
    pub drag: Option<CardDrag>,
    pub resize: Option<CardResize>,
    pub space_held: bool,
    pub middle_down: bool,
    pub last_pointer: [f32; 2],
    pub viewport: [f32; 2],
    pub viewport_measured: bool,
    pub center_pending: Option<NoteId>,
    pub selected: Option<NoteId>,
    pub editing: Option<NoteId>,
    pub edit: rune::TextEdit,
    pub fit_requested: bool,
}

impl Default for CanvasState {
    fn default() -> Self {
        Self {
            camera: Camera::default(),
            z: Vec::new(),
            drag: None,
            resize: None,
            space_held: false,
            middle_down: false,
            last_pointer: [0.0, 0.0],
            viewport: [1024.0, 700.0],
            viewport_measured: false,
            center_pending: None,
            selected: None,
            editing: None,
            edit: rune::TextEdit::new(""),
            fit_requested: false,
        }
    }
}

impl CanvasState {
    pub fn sync_order(&mut self, nodes: &BTreeMap<String, CanvasNode>) {
        self.z.retain(|id| nodes.contains_key(id.as_str()));
        for id in nodes.keys() {
            let id = NoteId::new(id.clone());
            if !self.z.contains(&id) {
                self.z.push(id);
            }
        }
    }

    pub fn bring_to_front(&mut self, id: &NoteId) {
        self.z.retain(|other| other != id);
        self.z.push(id.clone());
    }

    pub fn world_center(&self) -> [f32; 2] {
        self.camera
            .screen_to_world([self.viewport[0] * 0.5, self.viewport[1] * 0.5])
    }

    pub fn new_card_position(&self) -> (f32, f32) {
        let center = self.world_center();
        (center[0] - 160.0, center[1] - 120.0)
    }

    pub fn begin_edit(&mut self, id: NoteId, text: String) {
        self.editing = Some(id);
        self.edit = rune::TextEdit::new(text);
        self.edit.set_caret(0);
    }

    pub fn end_edit(&mut self) {
        self.editing = None;
    }

    pub fn apply_drag(
        &mut self,
        dx: f32,
        dy: f32,
        shift: bool,
        nodes: &mut BTreeMap<String, CanvasNode>,
    ) {
        let Some(drag) = self.drag.as_ref() else {
            return;
        };
        let z = self.camera.zoom.max(0.01);
        let Some(node) = nodes.get_mut(drag.id.as_str()) else {
            return;
        };
        let mut x = drag.start_x + dx / z;
        let mut y = drag.start_y + dy / z;
        if shift {
            x = (x / GRID).round() * GRID;
            y = (y / GRID).round() * GRID;
        }
        node.x = x;
        node.y = y;
        node.clamp();
    }

    pub fn apply_resize(&mut self, dx: f32, dy: f32, nodes: &mut BTreeMap<String, CanvasNode>) {
        let Some(resize) = self.resize.as_ref() else {
            return;
        };
        let z = self.camera.zoom.max(0.01);
        let Some(node) = nodes.get_mut(resize.id.as_str()) else {
            return;
        };
        node.width = resize.start_w + dx / z;
        node.height = resize.start_h + dy / z;
        node.clamp();
    }

    pub fn auto_arrange(&mut self, nodes: &mut BTreeMap<String, CanvasNode>) {
        let mut ids: Vec<String> = nodes.keys().cloned().collect();
        ids.sort();
        for (i, id) in ids.iter().enumerate() {
            let col = (i % 3) as f32;
            let row = (i / 3) as f32;
            if let Some(node) = nodes.get_mut(id) {
                node.x = 96.0 + col * 380.0;
                node.y = 96.0 + row * 320.0;
                node.width = node.width.clamp(CanvasNode::MIN_WIDTH, 360.0);
                node.height = node.height.clamp(CanvasNode::MIN_HEIGHT, 280.0);
            }
        }
        self.fit_requested = true;
    }

    pub fn on_wheel(&mut self, ev: &rune::WheelEvent) {
        if ev.mods.cmd {
            let factor = (-ev.dy * 0.005).clamp(-0.4, 0.4).exp();
            self.camera.zoom_at(factor, [ev.x, ev.y]);
        } else {
            self.camera.pan_by(ev.dx, ev.dy);
        }
    }

    pub fn on_magnify(&mut self, ev: &rune::MagnifyEvent) {
        self.camera.zoom_at(1.0 + ev.delta, [ev.x, ev.y]);
    }

    pub fn edges(
        &self,
        nodes: &BTreeMap<String, CanvasNode>,
        links: &[(NoteId, NoteId)],
    ) -> Vec<ScreenEdge> {
        let mut out = Vec::new();
        for (from, to) in links {
            let Some(a) = nodes.get(from.as_str()) else {
                continue;
            };
            let Some(b) = nodes.get(to.as_str()) else {
                continue;
            };
            let ar = self.camera.node_screen_rect(a);
            let br = self.camera.node_screen_rect(b);
            let header = 42.0 * self.camera.zoom;
            let anchor_y = |rect: [f32; 4], node: &CanvasNode| {
                if node.collapsed {
                    rect[1] + rect[3] * 0.5
                } else {
                    rect[1] + header + (rect[3] - header) * 0.35
                }
            };
            let from_left = ar[0] + ar[2] * 0.5 < br[0] + br[2] * 0.5;
            let start = if from_left {
                [ar[0] + ar[2], anchor_y(ar, a)]
            } else {
                [ar[0], anchor_y(ar, a)]
            };
            let end = if from_left {
                [br[0], anchor_y(br, b)]
            } else {
                [br[0] + br[2], anchor_y(br, b)]
            };
            let reach = ((end[0] - start[0]).abs() * 0.5).clamp(40.0, 220.0);
            let c1 = [start[0] + if from_left { reach } else { -reach }, start[1]];
            let c2 = [end[0] + if from_left { -reach } else { reach }, end[1]];
            out.push((start, c1, c2, end));
        }
        out
    }
}

pub fn grid_shape(viewport: [f32; 2], camera: Camera, line: Color, major: Color) -> Shape {
    let step = (32.0 * camera.zoom).clamp(24.0, 64.0);
    let major_step = step * 4.0;
    let ox = camera.pan[0].rem_euclid(step);
    let oy = camera.pan[1].rem_euclid(step);
    let mut shape = Shape::new();
    let mut x = ox - step;
    let mut i = 0i32;
    while x <= viewport[0] + step {
        let near_major = (x - camera.pan[0]).rem_euclid(major_step) < 0.5;
        shape = shape.line(
            [x, 0.0],
            [x, viewport[1]],
            1.0,
            LineCap::Butt,
            if near_major { major } else { line },
        );
        x += step;
        i += 1;
        if i > 400 {
            break;
        }
    }
    let mut y = oy - step;
    let mut j = 0i32;
    while y <= viewport[1] + step {
        let near_major = (y - camera.pan[1]).rem_euclid(major_step) < 0.5;
        shape = shape.line(
            [0.0, y],
            [viewport[0], y],
            1.0,
            LineCap::Butt,
            if near_major { major } else { line },
        );
        y += step;
        j += 1;
        if j > 400 {
            break;
        }
    }
    shape
}

pub fn links_shape(edges: &[ScreenEdge], color: Color) -> Shape {
    let mut shape = Shape::new();
    for (start, c1, c2, end) in edges {
        let path = Path::new().move_to(*start).cubic_to(*c1, *c2, *end);
        shape = shape.stroke_path(&path, 1.25, LineCap::Round, color);
    }
    shape
}

pub fn minimap_shape(
    nodes: &BTreeMap<String, CanvasNode>,
    camera: Camera,
    viewport: [f32; 2],
    size: [f32; 2],
    selected: Option<&NoteId>,
    colors: MinimapColors,
) -> Shape {
    let mut shape = Shape::new();
    if nodes.is_empty() {
        return shape;
    }
    let mut min = [f32::INFINITY; 2];
    let mut max = [f32::NEG_INFINITY; 2];
    for node in nodes.values() {
        min[0] = min[0].min(node.x);
        min[1] = min[1].min(node.y);
        max[0] = max[0].max(node.x + node.width);
        max[1] = max[1].max(node.y + node.effective_height());
    }
    let world_view = [
        camera.screen_to_world([0.0, 0.0]),
        camera.screen_to_world(viewport),
    ];
    min[0] = min[0].min(world_view[0][0]);
    min[1] = min[1].min(world_view[0][1]);
    max[0] = max[0].max(world_view[1][0]);
    max[1] = max[1].max(world_view[1][1]);
    let span = [(max[0] - min[0]).max(1.0), (max[1] - min[1]).max(1.0)];
    let pad = 6.0;
    let scale = ((size[0] - pad * 2.0) / span[0]).min((size[1] - pad * 2.0) / span[1]);
    let ox = pad + (size[0] - pad * 2.0 - span[0] * scale) * 0.5;
    let oy = pad + (size[1] - pad * 2.0 - span[1] * scale) * 0.5;
    let map = |x: f32, y: f32| [ox + (x - min[0]) * scale, oy + (y - min[1]) * scale];

    for (id, node) in nodes {
        let a = map(node.x, node.y);
        let b = map(node.x + node.width, node.y + node.effective_height());
        let rect = vec![[a[0], a[1]], [b[0], a[1]], [b[0], b[1]], [a[0], b[1]]];
        let is_selected = selected.map(|s| s.as_str() == id.as_str()).unwrap_or(false);
        shape = shape.fill(
            rect,
            if is_selected {
                colors.active
            } else {
                colors.card
            },
        );
    }
    let a = map(world_view[0][0], world_view[0][1]);
    let b = map(world_view[1][0], world_view[1][1]);
    let path = Path::new()
        .move_to(a)
        .line_to([b[0], a[1]])
        .line_to(b)
        .line_to([a[0], b[1]])
        .close();
    shape.stroke_path(&path, 1.0, LineCap::Butt, colors.frame)
}

/// Resolve a minimap press into the world point it shows.
pub fn minimap_world_at(
    point: [f32; 2],
    nodes: &BTreeMap<String, CanvasNode>,
    camera: Camera,
    viewport: [f32; 2],
    size: [f32; 2],
) -> Option<[f32; 2]> {
    if nodes.is_empty() {
        return None;
    }
    let mut min = [f32::INFINITY; 2];
    let mut max = [f32::NEG_INFINITY; 2];
    for node in nodes.values() {
        min[0] = min[0].min(node.x);
        min[1] = min[1].min(node.y);
        max[0] = max[0].max(node.x + node.width);
        max[1] = max[1].max(node.y + node.effective_height());
    }
    let world_view = [
        camera.screen_to_world([0.0, 0.0]),
        camera.screen_to_world(viewport),
    ];
    min[0] = min[0].min(world_view[0][0]);
    min[1] = min[1].min(world_view[0][1]);
    max[0] = max[0].max(world_view[1][0]);
    max[1] = max[1].max(world_view[1][1]);
    let span = [(max[0] - min[0]).max(1.0), (max[1] - min[1]).max(1.0)];
    let pad = 6.0;
    let scale = ((size[0] - pad * 2.0) / span[0]).min((size[1] - pad * 2.0) / span[1]);
    let ox = pad + (size[0] - pad * 2.0 - span[0] * scale) * 0.5;
    let oy = pad + (size[1] - pad * 2.0 - span[1] * scale) * 0.5;
    Some([
        min[0] + (point[0] - ox) / scale,
        min[1] + (point[1] - oy) / scale,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_world_round_trip() {
        let camera = Camera {
            zoom: 1.75,
            pan: [120.0, -40.0],
        };
        let world = [312.0, 88.5];
        let screen = camera.world_to_screen(world);
        let back = camera.screen_to_world(screen);
        assert!((back[0] - world[0]).abs() < 0.001);
        assert!((back[1] - world[1]).abs() < 0.001);
    }

    #[test]
    fn zoom_keeps_the_pointer_world_point_still() {
        let mut camera = Camera::default();
        let at = [400.0, 300.0];
        let before = camera.screen_to_world(at);
        camera.zoom_at(1.5, at);
        let after = camera.screen_to_world(at);
        assert!((before[0] - after[0]).abs() < 0.001);
        assert!((before[1] - after[1]).abs() < 0.001);
    }

    #[test]
    fn fit_frames_a_pair_of_cards() {
        let mut nodes = BTreeMap::new();
        nodes.insert(
            "a".into(),
            CanvasNode {
                x: 0.0,
                y: 0.0,
                width: 320.0,
                height: 240.0,
                ..CanvasNode::default()
            },
        );
        nodes.insert(
            "b".into(),
            CanvasNode {
                x: 800.0,
                y: 400.0,
                width: 320.0,
                height: 240.0,
                ..CanvasNode::default()
            },
        );
        let mut camera = Camera::default();
        camera.fit(&nodes, [1200.0, 800.0]);
        assert!(camera.zoom > MIN_ZOOM && camera.zoom <= MAX_ZOOM);
    }

    #[test]
    fn auto_arrange_uses_three_columns() {
        let mut nodes = BTreeMap::new();
        for i in 0..4 {
            nodes.insert(format!("n{i}"), CanvasNode::default());
        }
        let mut canvas = CanvasState::default();
        canvas.auto_arrange(&mut nodes);
        assert_eq!(nodes.get("n0").unwrap().x, 96.0);
        assert!(nodes.get("n3").unwrap().y > nodes.get("n0").unwrap().y);
    }

    #[test]
    fn grid_shape_is_bounded() {
        let shape = grid_shape(
            [900.0, 600.0],
            Camera::default(),
            Color::WHITE,
            Color::WHITE,
        );
        let _ = shape;
    }
}
