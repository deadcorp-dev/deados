//! Explicit texture transfers use bytes in buffer footprints and texels
//! in boxes. All offsets are checked at 64 bits before narrowing on i386.
use super::*;
use deados_bindings::Rect;

struct Image {
    resource: *mut Resource,
    mip: u32,
    format: u32,
    offset: usize,
    pitch: usize,
    width: u32,
    height: u32,
}

impl Image {
    unsafe fn resolve(d: *mut Device, location: *const TextureCopyLocation) -> Result<Self, i32> {
        if location.is_null() {
            return Err(ARG);
        }
        unsafe {
            let resource = (&raw const (*location).resource)
                .read_unaligned()
                .cast::<Resource>();
            if !belongs(resource, &RESOURCE_TABLE, d) {
                return Err(ARG);
            }
            let desc = (*resource).desc;
            match (
                (&raw const (*location).kind).read_unaligned(),
                desc.dimension,
            ) {
                (0, RESOURCE_DIMENSION_TEXTURE1D | RESOURCE_DIMENSION_TEXTURE2D) => {
                    let mip = (&raw const (*location).location.index).read_unaligned();
                    if mip >= Mips::all(&desc).count {
                        return Err(ARG);
                    }
                    let image = layout::transfer(&desc, mip);
                    let side = Unit::new(desc.format).ok_or(ARG)?.side;
                    Ok(Self {
                        resource,
                        mip,
                        format: image.format,
                        offset: if desc.format == D24S8 {
                            0
                        } else {
                            offset(&desc, mip)
                        },
                        pitch: if desc.format == D24S8 {
                            row_bytes(&desc)
                        } else {
                            row_bytes(&image)
                        } as usize,
                        // The final physical block can outgrow the logical mip.
                        width: (image.width as u32).next_multiple_of(side),
                        height: image.height.next_multiple_of(side),
                    })
                }
                (1, BUFFER) => {
                    let fp = (&raw const (*location).location.footprint).read_unaligned();
                    let unit = Unit::transfer(fp.format).ok_or(ARG)?;
                    let bytes = unit.row_bytes(fp.width.into());
                    if fp.offset % 512 != 0
                        || fp.pitch % 256 != 0
                        || fp.width == 0
                        || fp.height == 0
                        || fp.width % unit.side != 0
                        || fp.height % unit.side != 0
                        || fp.depth != 1
                        || u64::from(fp.pitch) < bytes
                    {
                        return Err(ARG);
                    }
                    let last = u64::from(fp.height / unit.side - 1) * u64::from(fp.pitch);
                    if fp.offset > desc.width
                        || last > desc.width - fp.offset
                        || bytes > desc.width - fp.offset - last
                    {
                        return Err(ARG);
                    }
                    Ok(Self {
                        resource,
                        mip: 0,
                        format: fp.format,
                        offset: fp.offset as usize,
                        pitch: fp.pitch as usize,
                        width: fp.width,
                        height: fp.height,
                    })
                }
                _ => Err(ARG),
            }
        }
    }

    fn start(&self, x: u32, y: u32, unit: Unit) -> usize {
        // Both coordinates fall inside a nonempty validated view.
        self.offset
            + (y / unit.side) as usize * self.pitch
            + (x / unit.side) as usize * unit.bytes as usize
    }
}

impl Op {
    pub(in crate::dxgi::d3d12) unsafe fn texture(
        d: *mut Device,
        destination: *const TextureCopyLocation,
        x: u32,
        y: u32,
        z: u32,
        source: *const TextureCopyLocation,
        area: *const CopyBox,
    ) -> Result<Self, i32> {
        unsafe {
            let a = Image::resolve(d, source)?;
            let b = Image::resolve(d, destination)?;
            if (a.resource == b.resource && a.mip == b.mip)
                || a.format != b.format
                || z != 0
                || (*a.resource).heap.kind == READBACK
                || (*b.resource).heap.kind == UPLOAD
                || ((*a.resource).desc.dimension == BUFFER
                    && (*b.resource).desc.dimension == BUFFER)
            {
                return Err(ARG);
            }
            // Depth-stencil copies cover the complete subresource.
            let plane = if (*a.resource).desc.format == D24S8 {
                Some(a.mip)
            } else if (*b.resource).desc.format == D24S8 {
                Some(b.mip)
            } else {
                None
            };
            if (plane.is_some() || depth_format(a.format))
                && (!area.is_null()
                    || x != 0
                    || y != 0
                    || a.width != b.width
                    || a.height != b.height)
            {
                return Err(ARG);
            }
            let r = if area.is_null() {
                CopyBox {
                    left: 0,
                    top: 0,
                    front: 0,
                    right: a.width,
                    bottom: a.height,
                    back: 1,
                }
            } else {
                area.read_unaligned()
            };
            if r.front != 0
                || r.back != 1
                || r.left >= r.right
                || r.top >= r.bottom
                || r.right > a.width
                || r.bottom > a.height
                || x >= b.width
                || y >= b.height
                || r.right - r.left > b.width - x
                || r.bottom - r.top > b.height - y
            {
                return Err(ARG);
            }
            let unit = Unit::transfer(a.format).ok_or(ARG)?;
            if [r.left, r.top, r.right, r.bottom, x, y]
                .iter()
                .any(|v| v % unit.side != 0)
            {
                return Err(ARG);
            }
            Ok(Self::Copy {
                from: Pin::new(a.resource),
                to: Pin::new(b.resource),
                levels: [Mips::one(a.mip), Mips::one(b.mip)],
                plane,
                src: a.start(r.left, r.top, unit),
                dst: b.start(x, y, unit),
                bytes: ((r.right - r.left) / unit.side) as usize * unit.bytes as usize,
                rows: ((r.bottom - r.top) / unit.side) as usize,
                src_pitch: a.pitch,
                dst_pitch: b.pitch,
            })
        }
    }

    pub(in crate::dxgi::d3d12) unsafe fn clear(
        p: *mut Resource,
        value: u32,
        planes: u32,
        area: *const Rect,
    ) -> Result<Self, i32> {
        unsafe {
            let desc = (*p).desc;
            let rect = if area.is_null() {
                Rect {
                    left: 0,
                    top: 0,
                    right: desc.width as i32,
                    bottom: desc.height as i32,
                }
            } else {
                area.read_unaligned()
            };
            if rect.left < 0
                || rect.top < 0
                || rect.right < rect.left
                || rect.bottom < rect.top
                || rect.right as u64 > desc.width
                || rect.bottom as u32 > desc.height
            {
                return Err(ARG);
            }
            Ok(Self::Clear {
                target: Pin::new(p),
                rect,
                value,
                planes,
            })
        }
    }
}

// SAFETY: Image::resolve bounds the entire row in each resource. A
// texture holds four bytes per texel and a footprint holds four bytes
// for depth or one for stencil. Source and destination cannot overlap.
pub(super) unsafe fn copy_plane_row(
    plane: u32,
    bytes: usize,
    src: *const u8,
    dst: *mut u8,
    src_packed: bool,
    dst_packed: bool,
) {
    let (shift, mask, width) = if plane == 0 {
        (0, 0x00ff_ffff, bytes / 4)
    } else {
        (24, 0xff, bytes)
    };
    unsafe {
        for x in 0..width {
            let code = if src_packed {
                (src.cast::<u32>().add(x).read() >> shift) & mask
            } else if plane == 0 {
                src.cast::<u32>().add(x).read() & mask
            } else {
                u32::from(src.add(x).read())
            };
            if dst_packed {
                let p = dst.cast::<u32>().add(x);
                p.write((p.read() & !(mask << shift)) | (code << shift));
            } else if plane == 0 {
                dst.cast::<u32>().add(x).write(code);
            } else {
                dst.add(x).write(code as u8);
            }
        }
    }
}
