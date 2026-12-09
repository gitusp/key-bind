use serde::Deserialize;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    Left,
    Right,
    Top,
    Bottom,
    Fill,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    fn contains(self, x: f64, y: f64) -> bool {
        (self.x..self.x + self.width).contains(&x) && (self.y..self.y + self.height).contains(&y)
    }

    fn part(self, place: Place) -> Rect {
        let mid_x = (self.x + self.width / 2.0).floor();
        let mid_y = (self.y + self.height / 2.0).floor();
        match place {
            Place::Left => Rect {
                width: mid_x - self.x,
                ..self
            },
            Place::Right => Rect {
                x: mid_x,
                width: self.x + self.width - mid_x,
                ..self
            },
            Place::Top => Rect {
                height: mid_y - self.y,
                ..self
            },
            Place::Bottom => Rect {
                y: mid_y,
                height: self.y + self.height - mid_y,
                ..self
            },
            Place::Fill => self,
        }
    }
}

/// A display as NSScreen reports it: the origin is the bottom-left corner of
/// the primary display, and y grows up.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Screen {
    pub frame: Rect,
    pub visible_frame: Rect,
}

/// `window` and the result use Accessibility coordinates: the origin is the
/// top-left corner of the primary display, and y grows down. The first screen
/// is the primary display.
pub fn target(place: Place, window: Rect, screens: &[Screen]) -> Option<Rect> {
    let primary = screens.first()?;
    let flip = |rect: Rect| Rect {
        y: primary.frame.height - (rect.y + rect.height),
        ..rect
    };
    let center_x = window.x + window.width / 2.0;
    let center_y = window.y + window.height / 2.0;
    let screen = screens
        .iter()
        .find(|screen| flip(screen.frame).contains(center_x, center_y))
        .unwrap_or(primary);
    Some(flip(screen.visible_frame).part(place))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    /// 1440x900 with a 25 pt menu bar at the top and a 60 pt Dock at the bottom.
    fn laptop() -> Screen {
        Screen {
            frame: rect(0.0, 0.0, 1440.0, 900.0),
            visible_frame: rect(0.0, 60.0, 1440.0, 815.0),
        }
    }

    const WINDOW: Rect = Rect {
        x: 100.0,
        y: 200.0,
        width: 400.0,
        height: 300.0,
    };

    #[test]
    fn places_within_the_visible_frame_with_a_top_left_origin() {
        let screens = [laptop()];
        let at = |place| target(place, WINDOW, &screens);
        assert_eq!(at(Place::Left), Some(rect(0.0, 25.0, 720.0, 815.0)));
        assert_eq!(at(Place::Right), Some(rect(720.0, 25.0, 720.0, 815.0)));
        assert_eq!(at(Place::Top), Some(rect(0.0, 25.0, 1440.0, 407.0)));
        assert_eq!(at(Place::Bottom), Some(rect(0.0, 432.0, 1440.0, 408.0)));
        assert_eq!(at(Place::Fill), Some(rect(0.0, 25.0, 1440.0, 815.0)));
    }

    #[test]
    fn halves_of_an_odd_size_tile_without_a_gap_or_overlap() {
        let screens = [Screen {
            frame: rect(0.0, 0.0, 1441.0, 901.0),
            visible_frame: rect(0.0, 0.0, 1441.0, 901.0),
        }];
        let at = |place| target(place, WINDOW, &screens).unwrap();
        let (left, right) = (at(Place::Left), at(Place::Right));
        assert_eq!(left, rect(0.0, 0.0, 720.0, 901.0));
        assert_eq!(right, rect(720.0, 0.0, 721.0, 901.0));
        let (top, bottom) = (at(Place::Top), at(Place::Bottom));
        assert_eq!(top, rect(0.0, 0.0, 1441.0, 450.0));
        assert_eq!(bottom, rect(0.0, 450.0, 1441.0, 451.0));
    }

    #[test]
    fn picks_the_screen_left_of_the_primary_that_holds_the_window_center() {
        let left = Screen {
            frame: rect(-1920.0, -180.0, 1920.0, 1080.0),
            visible_frame: rect(-1920.0, -180.0, 1920.0, 1055.0),
        };
        let screens = [laptop(), left];
        let window = rect(-600.0, 300.0, 800.0, 400.0);
        assert_eq!(
            target(Place::Left, window, &screens),
            Some(rect(-1920.0, 25.0, 960.0, 1055.0))
        );
    }

    #[test]
    fn picks_the_screen_above_the_primary_that_holds_the_window_center() {
        let above = Screen {
            frame: rect(0.0, 900.0, 1920.0, 1080.0),
            visible_frame: rect(0.0, 900.0, 1920.0, 1055.0),
        };
        let screens = [laptop(), above];
        let window = rect(200.0, -700.0, 800.0, 400.0);
        assert_eq!(
            target(Place::Fill, window, &screens),
            Some(rect(0.0, -1055.0, 1920.0, 1055.0))
        );
        assert_eq!(
            target(Place::Bottom, window, &screens),
            Some(rect(0.0, -528.0, 1920.0, 528.0))
        );
    }

    #[test]
    fn a_window_centered_off_every_screen_goes_to_the_primary() {
        let above = Screen {
            frame: rect(0.0, 900.0, 1920.0, 1080.0),
            visible_frame: rect(0.0, 900.0, 1920.0, 1055.0),
        };
        let screens = [laptop(), above];
        let window = rect(3000.0, 3000.0, 400.0, 300.0);
        assert_eq!(
            target(Place::Fill, window, &screens),
            Some(rect(0.0, 25.0, 1440.0, 815.0))
        );
    }

    #[test]
    fn no_screens_means_no_target() {
        assert_eq!(target(Place::Fill, WINDOW, &[]), None);
    }
}
