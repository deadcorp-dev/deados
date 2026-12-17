//! Windowed BasicRender presents use the same retained client plane as GDI.
//! No caller can address nonclient chrome or write the scanout aperture.
use super::Session;
use crate::graphics::{
    device::{Error, Result},
    render::{Blit, RasterOp},
    surface::{Layout, Surface},
};

impl Session<'_> {
    pub fn present_client(
        &mut self,
        owner: u32,
        window: u32,
        bytes: &[u8],
        layout: Layout,
        blit: Blit,
    ) -> Result<()> {
        let index = self
            .index(owner, window)
            .map_err(|_| Error::InvalidHandle)?;
        let w = self.windows[index].unwrap();
        if w.paint_snapshot.is_some() {
            return Err(Error::Busy);
        }
        if blit.op != RasterOp::Copy {
            return Err(Error::Unsupported);
        }
        let client = self
            .client_rect(owner, window)
            .map_err(|_| Error::InvalidHandle)?;
        if client.right <= 0 || client.bottom <= 0 {
            return Err(Error::InvalidParameter);
        }
        let (left, top, ..) = w.insets();
        let pitch = w.width as usize * 4;
        let start = w.offset + top * pitch + left * 4;
        let storage = self
            .arena
            .get_mut(start..w.offset + w.bytes)
            .ok_or(Error::Lost)?;
        let mut dst = Surface::new(storage, client.right as u32, client.bottom as u32, pitch)
            .map_err(|_| Error::Lost)?;
        let copied = dst
            .blit(bytes, layout, blit)
            .map_err(|_| Error::InvalidParameter)?;
        if copied != 0 {
            self.windows[index].as_mut().unwrap().unpainted = false;
            let r = blit
                .target
                .clipped((client.right as u32, client.bottom as u32))
                .unwrap();
            self.damage_plane(
                w,
                left,
                top,
                deados_abi::Rect {
                    left: r.left,
                    top: r.top,
                    right: r.right,
                    bottom: r.bottom,
                },
            );
        }
        Ok(())
    }
}
