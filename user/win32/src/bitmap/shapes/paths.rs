//! A path is owned by its DC. Recording never paints. A successful
//! consuming operation removes the completed path.
use super::*;
#[derive(Default)]
pub(super) struct Path {
    pub(super) open: bool,
    points: Vec<Point>,
    counts: Vec<i32>,
    pub(super) separate: bool,
}
impl Path {
    pub(super) fn record(
        &mut self,
        points: &[Point],
        continued: bool,
        close: bool,
    ) -> Result<(), u32> {
        let start = !continued || self.separate || self.counts.is_empty();
        let tail = &points[usize::from(!start)..];
        if self.points.len() + tail.len() + usize::from(close) > 4096 {
            return Err(8);
        }
        self.points
            .try_reserve(tail.len() + usize::from(close))
            .map_err(|_| 8u32)?;
        if start {
            self.counts.try_reserve(1).map_err(|_| 8u32)?;
            self.counts.push(0)
        }
        self.points.extend_from_slice(tail);
        *self.counts.last_mut().unwrap() += tail.len() as i32;
        if close {
            self.finish()?
        }
        self.separate = close || !continued;
        Ok(())
    }
    fn finish(&mut self) -> Result<(), u32> {
        let n = self.counts.last_mut().ok_or(1003u32)?;
        if self.points.len() >= 4096 {
            return Err(8);
        }
        self.points.try_reserve(1).map_err(|_| 8u32)?;
        self.points
            .push(self.points[self.points.len() - *n as usize]);
        *n += 1;
        self.separate = true;
        Ok(())
    }
    fn area(&self, mode: i32) -> Result<Vec<Rect>, u32> {
        if self.points.is_empty() {
            return Ok(Vec::new());
        }
        regions::polygon(&self.points, &self.counts, mode)
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BeginPath(dc: Handle) -> i32 {
    access(|t| {
        t.style(dc)?.path = Some(Path {
            open: true,
            ..Path::default()
        });
        Ok(1)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AbortPath(dc: Handle) -> i32 {
    access(|t| {
        t.style(dc)?.path = None;
        Ok(1)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EndPath(dc: Handle) -> i32 {
    access(|t| {
        let path = t
            .style(dc)?
            .path
            .as_mut()
            .filter(|p| p.open)
            .ok_or(1003u32)?;
        path.open = false;
        Ok(1)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CloseFigure(dc: Handle) -> i32 {
    access(|t| {
        let path = t
            .style(dc)?
            .path
            .as_mut()
            .filter(|p| p.open && !p.separate)
            .ok_or(1003u32)?;
        path.finish()?;
        Ok(1)
    })
}
fn render(dc: Handle, fill: bool, outline: bool) -> i32 {
    access(|t| {
        t.with_target(dc, |dest, s, tools| {
            let p = s.path.as_ref().filter(|p| !p.open).ok_or(1003u32)?;
            if fill {
                let ink = brush(tools, s.brush, s.origin, s.dc_brush)?;
                for rect in p.area(s.poly_fill)? {
                    dest.paint(rect, &ink)?
                }
            }
            if outline {
                let ink = stroke(tools, s.pen, s.dc_pen)?;
                let mut at = 0;
                for count in &p.counts {
                    let shape = &p.points[at..at + *count as usize];
                    for pair in shape.windows(2) {
                        line(dest, pair[0], pair[1], &ink)?
                    }
                    if fill {
                        line(dest, *shape.last().unwrap(), shape[0], &ink)?
                    }
                    at += shape.len();
                }
            }
            s.path = None;
            Ok(())
        })
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FillPath(dc: Handle) -> i32 {
    render(dc, true, false)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn StrokePath(dc: Handle) -> i32 {
    render(dc, false, true)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn StrokeAndFillPath(dc: Handle) -> i32 {
    render(dc, true, true)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SelectClipPath(dc: Handle, mode: i32) -> i32 {
    if !(1..=5).contains(&mode) {
        return error(87);
    }
    access(|t| {
        let s = t.style(dc)?;
        let area = s
            .path
            .as_ref()
            .filter(|p| !p.open)
            .ok_or(1003u32)?
            .area(s.poly_fill)?;
        apply_clip(t, dc, Some(area), mode)?;
        t.style(dc)?.path = None;
        Ok(1)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WidenPath(dc: Handle) -> i32 {
    // The current pen implementation only supports cosmetic strokes.
    access(|t| {
        let s = t.style(dc)?;
        Err(if s.path.as_ref().is_some_and(|p| !p.open) {
            50
        } else {
            1003
        })
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetMiterLimit(dc: Handle, limit: f32, old: *mut f32) -> i32 {
    if !limit.is_finite() || limit < 1.0 {
        return error(87);
    }
    access(|t| {
        let s = t.style(dc)?;
        if !old.is_null() {
            unsafe { old.write(s.miter) }
        }
        s.miter = limit;
        Ok(1)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetMiterLimit(dc: Handle, out: *mut f32) -> i32 {
    if out.is_null() {
        return error(87);
    }
    access(|t| {
        unsafe { out.write(t.style(dc)?.miter) };
        Ok(1)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PolyBezierTo(dc: Handle, points: *const Point, count: u32) -> i32 {
    if points.is_null() || !(3..=384).contains(&count) || count % 3 != 0 {
        return error(87);
    }
    let mut input = Vec::new();
    if input.try_reserve_exact(count as usize + 1).is_err() {
        return error(8);
    }
    let Some(point) = access(|t| Ok(Some(t.style(dc)?.position))) else {
        return 0;
    };
    input.push(point);
    input.extend_from_slice(unsafe { core::slice::from_raw_parts(points, count as usize) });
    bezier(dc, &input, true)
}
