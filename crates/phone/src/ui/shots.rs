//! Pages as pictures. Drawing a page means hundreds of small shapes and texts; doing that for two
//! pages in every frame of a swipe is too slow on a phone. So each page is drawn once into a
//! texture when a finger lands on the screen, and only the pictures move.

use macroquad::miniquad::{BlendFactor, BlendState, Equation};
use macroquad::prelude::*;

use super::screen::{screen_dpi_scale, screen_height, screen_width};
use super::shapes;
use crate::core::layout::Rect;

/// The page on the screen and its neighbours.
const MAX: usize = 3;

/// Seconds a neighbour's picture is good enough.
const NEW: f64 = 3.0;

const VERTEX: &str = "#version 100
attribute vec3 position;
attribute vec2 texcoord;
varying lowp vec2 uv;
uniform mat4 Model;
uniform mat4 Projection;
void main() {
    gl_Position = Projection * Model * vec4(position, 1);
    uv = texcoord;
}";

const FRAGMENT: &str = "#version 100
precision mediump float;
varying highp vec2 uv;
uniform sampler2D Texture;
void main() {
    gl_FragColor = vec4(texture2D(Texture, uv).rgb, 1.0);
}";

struct Shot {
    page: usize,
    fresh: bool,
    /// When it was drawn.
    at: f64,
    target: RenderTarget,
}

#[derive(Default)]
pub struct Shots {
    list: Vec<Shot>,
    material: Option<Material>,
}

impl Shots {
    /// A new touch: the page in view may have changed, its neighbours only when their pictures
    /// are old (several swipes in a row stay quick). Textures are used again.
    pub fn expire(&mut self, current: usize) {
        for s in &mut self.list {
            s.fresh &= s.page != current && get_time() - s.at < NEW;
        }
    }

    /// Give the memory back.
    pub fn clear(&mut self) {
        self.list.clear();
    }

    pub fn has(&self, page: usize) -> bool {
        self.list.iter().any(|s| s.fresh && s.page == page)
    }

    /// Start drawing `page` into its picture; finish with [`end`]. `near` = the page in view,
    /// the picture farthest from it makes room.
    pub fn begin(&mut self, page: usize, near: usize) {
        // every pixel of the screen: clipping counts in those, too
        let k = screen_dpi_scale();
        let (w, h) = (
            (screen_width() * k).round() as u32,
            (screen_height() * k).round() as u32,
        );
        let size = vec2(w as f32, h as f32);
        self.list.retain(|s| s.target.texture.size() == size);
        let i = match self.list.iter().position(|s| !s.fresh || s.page == page) {
            Some(i) => i,
            None if self.list.len() < MAX => {
                self.list.push(Shot {
                    page,
                    fresh: true,
                    at: 0.0,
                    target: render_target(w.max(1), h.max(1)),
                });
                self.list.len() - 1
            }
            None => (0..self.list.len())
                .max_by_key(|i| self.list[*i].page.abs_diff(near))
                .unwrap_or(0),
        };
        let shot = &mut self.list[i];
        shot.page = page;
        shot.fresh = true;
        shot.at = get_time();
        let (w, h) = (screen_width(), screen_height());
        set_camera(&Camera2D {
            target: vec2(w / 2.0, h / 2.0),
            zoom: vec2(2.0 / w, 2.0 / h),
            render_target: Some(shot.target.clone()),
            ..Default::default()
        });
        shapes::into_texture(true);
    }

    /// Draw the parts `rects` of a picture, moved by `dx`.
    pub fn draw(&mut self, page: usize, dx: f32, rects: impl Iterator<Item = Rect>) {
        let Some(shot) = self.list.iter().find(|s| s.fresh && s.page == page) else {
            return;
        };
        if self.material.is_none() {
            // the pictures are opaque, whatever alpha the soft edges left in them
            let copy = BlendState::new(Equation::Add, BlendFactor::One, BlendFactor::Zero);
            self.material = load_material(
                ShaderSource::Glsl {
                    vertex: VERTEX,
                    fragment: FRAGMENT,
                },
                MaterialParams {
                    pipeline_params: PipelineParams {
                        color_blend: Some(copy),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )
            .ok();
        }
        if let Some(m) = &self.material {
            gl_use_material(m);
        }
        let size = shot.target.texture.size();
        let k = vec2(size.x / screen_width(), size.y / screen_height());
        for r in rects {
            draw_texture_ex(
                &shot.target.texture,
                r.x + dx,
                r.y,
                WHITE,
                DrawTextureParams {
                    dest_size: Some(vec2(r.w, r.h)),
                    source: Some(macroquad::prelude::Rect::new(
                        r.x * k.x,
                        r.y * k.y,
                        r.w * k.x,
                        r.h * k.y,
                    )),
                    ..Default::default()
                },
            );
        }
        gl_use_default_material();
    }
}

/// Back to the screen.
pub fn end() {
    shapes::into_texture(false);
    set_default_camera();
    super::screen::begin_frame();
}
