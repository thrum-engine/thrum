//! Lend only this viewer's drawing cursor to an authored frame callback.
use super::{PendingGeometry, PendingShape};
use crate::{
    Color, Draw2d, Rect, Seconds, Shape2d, Vec2,
    frame::look::{Looks, opacity},
};
use std::cell::RefCell;

impl Draw2d<'_> {
    /// Draw a filled rectangle for this picture, as one frame row whatever its size.
    ///
    /// ```
    /// fn box_fill(mut draw: thrum::Draw2d) {
    ///     let _ = draw.rect(thrum::Rect::centered(thrum::Vec2::ZERO, 4, 2))
    ///         .color(thrum::Color::rgba(0.0, 0.0, 0.0, 0.5));
    /// }
    /// ```
    #[cfg_attr(feature = "dev", track_caller)]
    pub fn rect(&mut self, rect: Rect) -> ShapeDraw<'_> {
        let index = self
            .looks
            .borrow_mut()
            .shapes
            .push(PendingShape::new(PendingGeometry::Rect(rect), Color::WHITE));
        ShapeDraw {
            looks: self.looks,
            index,
        }
    }

    /// Draw a straight line with square ends between two world points for this picture.
    /// Without [`LineDraw::width`] it is one output pixel wide at any zoom.
    ///
    /// ```
    /// fn segment(mut draw: thrum::Draw2d) {
    ///     let _ = draw.line(thrum::Vec2::ZERO, thrum::vec2(4, 2))
    ///         .color(thrum::Color::WHITE);
    /// }
    /// ```
    #[cfg_attr(feature = "dev", track_caller)]
    pub fn line(&mut self, from: Vec2, to: Vec2) -> LineDraw<'_> {
        let index = self.looks.borrow_mut().shapes.push(PendingShape::new(
            PendingGeometry::Line { from, to },
            Color::WHITE,
        ));
        LineDraw {
            looks: self.looks,
            index,
        }
    }

    /// Draw a line through a sequence of world points with no gap at a corner, for this
    /// picture. Without [`LineDraw::width`] it is one output pixel wide at any zoom.
    ///
    /// ```
    /// fn path(mut draw: thrum::Draw2d) {
    ///     let points = [thrum::vec2(0, 0), thrum::vec2(2, 1), thrum::vec2(4, 0)];
    ///     let _ = draw.polyline(&points).dashed(0.5, 0.25);
    /// }
    /// ```
    #[cfg_attr(feature = "dev", track_caller)]
    pub fn polyline(&mut self, points: &[Vec2]) -> LineDraw<'_> {
        let index = self.looks.borrow_mut().shapes.push(PendingShape::new(
            PendingGeometry::Polyline(points.to_vec()),
            Color::WHITE,
        ));
        LineDraw {
            looks: self.looks,
            index,
        }
    }

    /// Draw a filled disc centred at `at` with the given world `radius`, as one frame row.
    ///
    /// ```
    /// fn dot(mut draw: thrum::Draw2d) {
    ///     let _ = draw.circle(thrum::Vec2::ZERO, 1.5).color(thrum::Color::WHITE);
    /// }
    /// ```
    #[cfg_attr(feature = "dev", track_caller)]
    pub fn circle(&mut self, at: Vec2, radius: f32) -> ShapeDraw<'_> {
        let index = self.looks.borrow_mut().shapes.push(PendingShape::new(
            PendingGeometry::Circle { at, radius },
            Color::WHITE,
        ));
        ShapeDraw {
            looks: self.looks,
            index,
        }
    }

    /// Draw a circle's outline centred at `at` with the given world `radius`. Without
    /// [`RingDraw::width`] it is one output pixel wide at any zoom.
    ///
    /// ```
    /// fn aura(mut draw: thrum::Draw2d) {
    ///     let _ = draw.ring(thrum::Vec2::ZERO, 2.0).width(0.1);
    /// }
    /// ```
    #[cfg_attr(feature = "dev", track_caller)]
    pub fn ring(&mut self, at: Vec2, radius: f32) -> RingDraw<'_> {
        let index = self.looks.borrow_mut().shapes.push(PendingShape::new(
            PendingGeometry::Ring { at, radius },
            Color::WHITE,
        ));
        RingDraw {
            looks: self.looks,
            index,
        }
    }

    /// Draw a [`Shape2d`] at a world place for this picture, as the look draws it on an
    /// entity.
    ///
    /// ```
    /// fn marker(mut draw: thrum::Draw2d) {
    ///     let _ = draw.shape(thrum::Shape2d::triangle(1), thrum::vec2(0, 2));
    /// }
    /// ```
    #[cfg_attr(feature = "dev", track_caller)]
    pub fn shape(&mut self, shape: Shape2d, at: Vec2) -> ShapeDraw<'_> {
        let color = shape.color;
        let index = self.looks.borrow_mut().shapes.push(PendingShape::new(
            PendingGeometry::Shape { shape, at },
            color,
        ));
        ShapeDraw {
            looks: self.looks,
            index,
        }
    }
}

/// Settings for a filled rectangle, disc or [`Shape2d`] drawn in the current picture.
///
/// ```
/// fn panel(mut draw: thrum::Draw2d) {
///     draw.rect(thrum::Rect::centered(thrum::Vec2::ZERO, 4, 2))
///         .color(thrum::Color::rgba(1.0, 1.0, 1.0, 0.5))
///         .layer(1)
///         .lasting(thrum::seconds(0.4));
/// }
/// ```
pub struct ShapeDraw<'a> {
    looks: &'a RefCell<Looks>,
    index: usize,
}

impl ShapeDraw<'_> {
    fn set(self, change: impl FnOnce(&mut PendingShape)) -> Self {
        change(self.looks.borrow_mut().shapes.at_mut(self.index));
        self
    }

    /// Set the shape's colour, including its opacity.
    ///
    /// ```
    /// fn tint(draw: thrum::ShapeDraw<'_>) { let _ = draw.color(thrum::Color::GREY); }
    /// ```
    #[must_use = "the shape is drawn either way; chain the next setting or end the statement"]
    pub fn color(self, color: Color) -> Self {
        self.set(|shape| shape.color = color)
    }

    /// Sort the shape on a layer among the sprites.
    ///
    /// ```
    /// fn over(draw: thrum::ShapeDraw<'_>) { let _ = draw.layer(1); }
    /// ```
    #[must_use = "the shape is drawn either way; chain the next setting or end the statement"]
    pub fn layer(self, layer: i32) -> Self {
        self.set(|shape| shape.layer = layer)
    }

    /// Set an explicit sort value within the layer.
    ///
    /// ```
    /// fn order(draw: thrum::ShapeDraw<'_>) { let _ = draw.sort(2.0); }
    /// ```
    #[must_use = "the shape is drawn either way; chain the next setting or end the statement"]
    pub fn sort(self, value: f32) -> Self {
        self.set(|shape| shape.sort = Some(value))
    }

    /// Draw the shape at its own colour in a lit scene, whatever light falls on it.
    ///
    /// ```
    /// fn bright(draw: thrum::ShapeDraw<'_>) { let _ = draw.unlit(); }
    /// ```
    #[must_use = "the shape is drawn either way; chain the next setting or end the statement"]
    pub fn unlit(self) -> Self {
        self.set(|shape| shape.unlit = true)
    }

    /// Add the shape's colour to what is under it by an amount from 0 to 1.
    ///
    /// ```
    /// fn halo(draw: thrum::ShapeDraw<'_>) { let _ = draw.glow(1.0); }
    /// ```
    #[must_use = "the shape is drawn either way; chain the next setting or end the statement"]
    pub fn glow(self, amount: f32) -> Self {
        self.set(|shape| shape.glow = opacity(amount))
    }

    /// Keep the shape on the screen for a duration on the screen's clock.
    ///
    /// ```
    /// fn linger(draw: thrum::ShapeDraw<'_>) { draw.lasting(thrum::seconds(0.4)); }
    /// ```
    pub fn lasting(self, duration: Seconds) {
        let duration = duration.num().float().max(0.0);
        let _ = self.set(|shape| shape.duration = Some(duration));
    }
}

/// Settings for a line or polyline drawn in the current picture.
///
/// ```
/// fn path(mut draw: thrum::Draw2d) {
///     draw.line(thrum::Vec2::ZERO, thrum::vec2(6, 0))
///         .width(0.1)
///         .dashed(0.5, 0.25)
///         .color(thrum::Color::WHITE)
///         .lasting(thrum::seconds(0.4));
/// }
/// ```
pub struct LineDraw<'a> {
    looks: &'a RefCell<Looks>,
    index: usize,
}

impl LineDraw<'_> {
    fn set(self, change: impl FnOnce(&mut PendingShape)) -> Self {
        change(self.looks.borrow_mut().shapes.at_mut(self.index));
        self
    }

    /// Set the line's stroke width in world units. Without this, it is one output pixel wide.
    ///
    /// ```
    /// fn thick(draw: thrum::LineDraw<'_>) { let _ = draw.width(0.2); }
    /// ```
    #[must_use = "the line is drawn either way; chain the next setting or end the statement"]
    pub fn width(self, width: f32) -> Self {
        self.set(|shape| shape.width = Some(width))
    }

    /// Draw the line as dashes of length `on` separated by gaps of length `off`, in world
    /// units. Each dash in view is one frame row.
    ///
    /// ```
    /// fn dotted(draw: thrum::LineDraw<'_>) { let _ = draw.dashed(1.0, 1.0); }
    /// ```
    #[must_use = "the line is drawn either way; chain the next setting or end the statement"]
    pub fn dashed(self, on: f32, off: f32) -> Self {
        self.set(|shape| shape.dashed = Some([on, off]))
    }

    /// Set the line's colour, including its opacity.
    ///
    /// ```
    /// fn tint(draw: thrum::LineDraw<'_>) { let _ = draw.color(thrum::Color::GREY); }
    /// ```
    #[must_use = "the line is drawn either way; chain the next setting or end the statement"]
    pub fn color(self, color: Color) -> Self {
        self.set(|shape| shape.color = color)
    }

    /// Sort the line on a layer among the sprites.
    ///
    /// ```
    /// fn over(draw: thrum::LineDraw<'_>) { let _ = draw.layer(1); }
    /// ```
    #[must_use = "the line is drawn either way; chain the next setting or end the statement"]
    pub fn layer(self, layer: i32) -> Self {
        self.set(|shape| shape.layer = layer)
    }

    /// Set an explicit sort value within the layer.
    ///
    /// ```
    /// fn order(draw: thrum::LineDraw<'_>) { let _ = draw.sort(2.0); }
    /// ```
    #[must_use = "the line is drawn either way; chain the next setting or end the statement"]
    pub fn sort(self, value: f32) -> Self {
        self.set(|shape| shape.sort = Some(value))
    }

    /// Draw the line at its own colour in a lit scene, whatever light falls on it.
    ///
    /// ```
    /// fn bright(draw: thrum::LineDraw<'_>) { let _ = draw.unlit(); }
    /// ```
    #[must_use = "the line is drawn either way; chain the next setting or end the statement"]
    pub fn unlit(self) -> Self {
        self.set(|shape| shape.unlit = true)
    }

    /// Add the line's colour to what is under it by an amount from 0 to 1.
    ///
    /// ```
    /// fn halo(draw: thrum::LineDraw<'_>) { let _ = draw.glow(1.0); }
    /// ```
    #[must_use = "the line is drawn either way; chain the next setting or end the statement"]
    pub fn glow(self, amount: f32) -> Self {
        self.set(|shape| shape.glow = opacity(amount))
    }

    /// Keep the line on the screen for a duration on the screen's clock.
    ///
    /// ```
    /// fn linger(draw: thrum::LineDraw<'_>) { draw.lasting(thrum::seconds(0.4)); }
    /// ```
    pub fn lasting(self, duration: Seconds) {
        let duration = duration.num().float().max(0.0);
        let _ = self.set(|shape| shape.duration = Some(duration));
    }
}

/// Settings for a ring drawn in the current picture.
///
/// ```
/// fn aura(mut draw: thrum::Draw2d) {
///     draw.ring(thrum::Vec2::ZERO, 2.0)
///         .width(0.1)
///         .color(thrum::Color::WHITE)
///         .lasting(thrum::seconds(0.4));
/// }
/// ```
pub struct RingDraw<'a> {
    looks: &'a RefCell<Looks>,
    index: usize,
}

impl RingDraw<'_> {
    fn set(self, change: impl FnOnce(&mut PendingShape)) -> Self {
        change(self.looks.borrow_mut().shapes.at_mut(self.index));
        self
    }

    /// Set the ring's stroke width in world units. Without this, it is one output pixel wide.
    ///
    /// ```
    /// fn thick(draw: thrum::RingDraw<'_>) { let _ = draw.width(0.2); }
    /// ```
    #[must_use = "the ring is drawn either way; chain the next setting or end the statement"]
    pub fn width(self, width: f32) -> Self {
        self.set(|shape| shape.width = Some(width))
    }

    /// Set the ring's colour, including its opacity.
    ///
    /// ```
    /// fn tint(draw: thrum::RingDraw<'_>) { let _ = draw.color(thrum::Color::GREY); }
    /// ```
    #[must_use = "the ring is drawn either way; chain the next setting or end the statement"]
    pub fn color(self, color: Color) -> Self {
        self.set(|shape| shape.color = color)
    }

    /// Sort the ring on a layer among the sprites.
    ///
    /// ```
    /// fn over(draw: thrum::RingDraw<'_>) { let _ = draw.layer(1); }
    /// ```
    #[must_use = "the ring is drawn either way; chain the next setting or end the statement"]
    pub fn layer(self, layer: i32) -> Self {
        self.set(|shape| shape.layer = layer)
    }

    /// Set an explicit sort value within the layer.
    ///
    /// ```
    /// fn order(draw: thrum::RingDraw<'_>) { let _ = draw.sort(2.0); }
    /// ```
    #[must_use = "the ring is drawn either way; chain the next setting or end the statement"]
    pub fn sort(self, value: f32) -> Self {
        self.set(|shape| shape.sort = Some(value))
    }

    /// Draw the ring at its own colour in a lit scene, whatever light falls on it.
    ///
    /// ```
    /// fn bright(draw: thrum::RingDraw<'_>) { let _ = draw.unlit(); }
    /// ```
    #[must_use = "the ring is drawn either way; chain the next setting or end the statement"]
    pub fn unlit(self) -> Self {
        self.set(|shape| shape.unlit = true)
    }

    /// Add the ring's colour to what is under it by an amount from 0 to 1.
    ///
    /// ```
    /// fn halo(draw: thrum::RingDraw<'_>) { let _ = draw.glow(1.0); }
    /// ```
    #[must_use = "the ring is drawn either way; chain the next setting or end the statement"]
    pub fn glow(self, amount: f32) -> Self {
        self.set(|shape| shape.glow = opacity(amount))
    }

    /// Keep the ring on the screen for a duration on the screen's clock.
    ///
    /// ```
    /// fn linger(draw: thrum::RingDraw<'_>) { draw.lasting(thrum::seconds(0.4)); }
    /// ```
    pub fn lasting(self, duration: Seconds) {
        let duration = duration.num().float().max(0.0);
        let _ = self.set(|shape| shape.duration = Some(duration));
    }
}
