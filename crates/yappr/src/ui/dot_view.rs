//! Puts the dots on the screen and keeps them moving.

use super::theme::{DARK_DOTS, theme};
use gpui_kit::*;
use std::time::{Duration, Instant};
use yappr_core::recorder::Levels;
use yappr_dots::{self as dots, Colours, Dot, Grid, Scene, Small};

/// Changing from one scene to another takes this long.
const BLEND: Duration = Duration::from_millis(220);
const FRAME: Duration = Duration::from_millis(33);
/// Dots further apart when speaking is live.
const LIVE_FRAME: Duration = Duration::from_millis(16);

/// How loud it was `n` frames ago, moving smoothly between measurements.
struct Voice {
    levels: Levels,
    count: u64,
    since: Instant,
}

impl Voice {
    fn new(levels: Levels) -> Self {
        Self {
            levels,
            count: 0,
            since: Instant::now(),
        }
    }

    fn read(&mut self) -> impl Fn(f32) -> f32 + use<> {
        let (count, levels) = self.levels.recent();
        if count != self.count {
            self.count = count;
            self.since = Instant::now();
        }
        let part = (self.since.elapsed().as_secs_f32() * dots::FPS).min(1.);
        move |n| dots::voice_of(&levels, part)(n)
    }
}

/// A large display, 57 by 13 dots.
pub struct Display {
    scene: Scene,
    started: Instant,
    from: Option<(Grid, Instant)>,
    voice: Voice,
    pitch: f32,
    _ticking: Task<()>,
}

fn tick<T: 'static>(cx: &mut Context<T>, every: impl Fn(&T) -> Duration + 'static) -> Task<()> {
    cx.spawn(async move |this, cx| {
        loop {
            let Ok(wait) = this.read_with(cx, |this, cx| {
                if cx.reduce_motion() {
                    Duration::from_millis(500)
                } else {
                    every(this)
                }
            }) else {
                return;
            };
            cx.background_executor().timer(wait).await;
            let still = cx.update(|cx| cx.reduce_motion());
            if !still && this.update(cx, |_, cx| cx.notify()).is_err() {
                return;
            }
        }
    })
}

impl Display {
    pub fn new(scene: Scene, pitch: f32, levels: Levels, cx: &mut Context<Self>) -> Self {
        Self {
            scene,
            started: Instant::now(),
            from: None,
            voice: Voice::new(levels),
            pitch,
            _ticking: tick(cx, |this: &Self| match this.scene {
                Scene::Voice => LIVE_FRAME,
                Scene::Failed if this.from.is_none() => Duration::from_millis(500),
                _ => FRAME,
            }),
        }
    }

    pub fn show(&mut self, scene: Scene, cx: &mut Context<Self>) {
        if self.scene != scene {
            let before = self.picture(&theme(cx).dots, cx.reduce_motion());
            self.from = (!cx.reduce_motion()).then(|| (before, Instant::now()));
            self.scene = scene;
            self.started = Instant::now();
            cx.notify();
        }
    }

    fn picture(&mut self, colours: &Colours, still: bool) -> Grid {
        // Standing still, each scene shows a moment that says what it is.
        let f = if still {
            match self.scene {
                Scene::Link => 16.,
                _ => 5.,
            }
        } else {
            let turn = if self.scene == Scene::Link {
                dots::LINK_LOOP
            } else {
                dots::LOOP
            };
            (self.started.elapsed().as_secs_f32() * dots::FPS) % turn
        };
        let level: Box<dyn Fn(f32) -> f32> = match self.scene {
            Scene::Voice => Box::new(self.voice.read()),
            _ => Box::new(|_| 0.),
        };
        let mut grid = dots::draw(self.scene, f, colours, &level);
        if let Some((before, at)) = &self.from {
            let t = at.elapsed().as_secs_f32() / BLEND.as_secs_f32();
            if t >= 1. {
                self.from = None;
            } else {
                for (dot, old) in grid
                    .as_flattened_mut()
                    .iter_mut()
                    .zip(before.as_flattened())
                {
                    *dot = old.towards(*dot, t);
                }
            }
        }
        grid
    }
}

fn colour(rgb: [f32; 3], a: f32) -> Hsla {
    Rgba {
        r: rgb[0],
        g: rgb[1],
        b: rgb[2],
        a,
    }
    .into()
}

/// The dots of one picture, drawn as smooth circles. Ordinary rounded boxes
/// would jump from one whole pixel to the next while they grow.
#[derive(Default)]
struct Dots(Vec<(Hsla, PathBuilder)>);

impl Dots {
    fn add(&mut self, middle: Point<Pixels>, radius: f32, colour: Hsla) {
        let at = |turn: f32, far: f32| {
            let angle = turn * std::f32::consts::TAU;
            middle + point(px(angle.cos() * far), px(angle.sin() * far))
        };
        let start = at(0., radius);
        let place = self.0.iter().position(|(c, _)| *c == colour);
        let place = place.unwrap_or_else(|| {
            self.0.push((colour, PathBuilder::fill()));
            self.0.len() - 1
        });
        let path = &mut self.0[place].1;
        path.move_to(start);
        // Eight curves are a circle to the eye.
        let outside = radius / (std::f32::consts::PI / 8.).cos();
        for n in 1..=8 {
            let turn = n as f32 / 8.;
            path.curve_to(at(turn, radius), at(turn - 1. / 16., outside));
        }
        path.close();
    }

    fn paint(self, window: &mut Window) {
        for (colour, path) in self.0 {
            if let Ok(path) = path.build() {
                window.paint_path(path, colour);
            }
        }
    }
}

impl Render for Display {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let still = cx.reduce_motion();
        let colours = theme(cx).dots;
        let grid = self.picture(&colours, still);
        let pitch = self.pitch;
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let mut dots = Dots::default();
                for (y, row) in grid.iter().enumerate() {
                    for (
                        x,
                        Dot {
                            radius,
                            alpha,
                            colour: rgb,
                        },
                    ) in row.iter().enumerate()
                    {
                        let at = point(px((x as f32 + 0.5) * pitch), px((y as f32 + 0.5) * pitch));
                        dots.add(bounds.origin + at, radius * pitch, colour(*rgb, *alpha));
                    }
                }
                dots.paint(window);
            },
        )
        .flex_none()
        .w(px(dots::WIDTH as f32 * pitch))
        .h(px(dots::HEIGHT as f32 * pitch))
    }
}

/// The small one, 9 by 5 dots.
pub struct SmallDisplay {
    state: Small,
    started: Instant,
    voice: Voice,
    /// In the overlay the dots are always the dark theme's.
    on_pill: bool,
    pitch: f32,
    _ticking: Task<()>,
}

impl SmallDisplay {
    pub fn new(
        state: Small,
        on_pill: bool,
        pitch: f32,
        levels: Levels,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            state,
            started: Instant::now(),
            voice: Voice::new(levels),
            on_pill,
            pitch,
            _ticking: tick(cx, |this: &Self| match this.state {
                Small::Voice => LIVE_FRAME,
                Small::Failed => Duration::from_millis(500),
                _ => FRAME,
            }),
        }
    }

    pub fn width(pitch: f32) -> f32 {
        dots::SMALL_WIDTH as f32 * pitch
    }

    pub fn show(&mut self, state: Small, cx: &mut Context<Self>) {
        if self.state != state {
            self.state = state;
            cx.notify();
        }
    }
}

impl Render for SmallDisplay {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colours = if self.on_pill {
            DARK_DOTS
        } else {
            theme(cx).dots
        };
        let f = if cx.reduce_motion() {
            4.
        } else {
            self.started.elapsed().as_secs_f32() * dots::FPS
        };
        // The voice enters on the left here as well.
        let voice = self.voice.read();
        let grid = dots::draw_small(self.state, f, &|x| voice(x) * 0.9);
        let ink = match self.state {
            Small::Voice => colours.voice,
            Small::Writing => colours.text,
            Small::Failed => colours.failed,
        };
        let pitch = self.pitch;
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let mut dots = Dots::default();
                for (y, row) in grid.iter().enumerate() {
                    for (x, radius) in row.iter().enumerate().filter(|(_, r)| **r > 0.02) {
                        let at = point(px((x as f32 + 0.5) * pitch), px((y as f32 + 0.5) * pitch));
                        dots.add(bounds.origin + at, radius * pitch, colour(ink, 1.));
                    }
                }
                dots.paint(window);
            },
        )
        .flex_none()
        .w(px(dots::SMALL_WIDTH as f32 * pitch))
        .h(px(dots::SMALL_HEIGHT as f32 * pitch))
    }
}
