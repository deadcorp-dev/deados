//! VirGL v1 wire encoder. See virtio_gpu.h and Mesa's virgl_protocol.h
//! and virgl_hw.h. The guest accepts vertices and texels. Context, handles,
//! state and TGSI programs are private constants.
use super::{B8G8R8X8_UNORM, RESOURCE, Region};
use crate::graphics::present::CursorMask;
use deados_abi::graphics::{TRIANGLE_SIDE, TRIANGLE_VERTICES};

pub const SIDE: u32 = TRIANGLE_SIDE as u32;
pub const PLANE: usize = TRIANGLE_SIDE * TRIANGLE_SIDE * 4;
// Includes the largest parallel UV stream and fixed state commands.
pub const PACKET: usize = 128 * 1024;
mod cursor;
pub use cursor::{CursorCache, CursorMove};
pub mod frame;

/// VIRTIO_GPU_CMD_SUBMIT_3D, shared by both VirGL packet encoders.
pub const SUBMIT_3D: u32 = 0x207;
mod geometry;
mod lighting;
mod motion;
pub use lighting::{Lighting, valid_groups, valid_objects};
pub use motion::CursorQueue;
mod texture;
pub use geometry::{GEOMETRY_BYTES, Geometry};
pub use texture::{CHUNK_BYTES, ImageHandles, SLOTS, TEXTURE_BYTES, Texture, valid_uv};
const CTX: u32 = 1;
const ONE: u32 = 0x3f800000;
const BGRA: u32 = 1;
const Z32: u32 = 18;
const FLOAT4: u32 = 31;
const R8: u32 = 64;
const STRIDE: u32 = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Resource {
    Color = 2,
    Depth = 3,
    Vertices = 4,
    Image = 5,
    Image1 = 6,
    Image2 = 7,
    Image3 = 8,
    Indices = 9,
    SecondColor = 10,
    SecondDepth = 11,
    CursorVertices = 12,
    FrameColor = 13,
}
use Resource::*;

/// Large retained clients share a single scanout-sized snapshot, bounded
/// by the frame API. The two fixed draw targets keep their original size.
#[derive(Clone, Copy)]
pub struct Snapshot {
    width: u32,
    height: u32,
}

impl Snapshot {
    pub fn for_screen(screen: Region) -> Self {
        use deados_abi::graphics::frame::MAX_SIDE;
        Self {
            width: screen.width.min(MAX_SIDE),
            height: screen.height.min(MAX_SIDE),
        }
    }

    fn fits(self, client: Region) -> bool {
        (1..=self.width).contains(&client.width) && (1..=self.height).contains(&client.height)
    }

    pub fn resource(client: Region) -> Resource {
        if client.width > SIDE || client.height > SIDE {
            FrameColor
        } else {
            SecondColor
        }
    }

    pub fn bytes(self) -> usize {
        (self.width * self.height * 4) as usize
    }

    pub fn create(self, address: u64) -> Option<[frame::Control; 3]> {
        use frame::Control;
        if self.bytes() == 0 || address == 0 || address % 4096 != 0 {
            return None;
        }
        address.checked_add(self.bytes() as u64)?;
        let id = FrameColor as u32;
        Some([
            Control::Create([id, 2, BGRA, 2 | 8, self.width, self.height, 0]),
            Control::Attach {
                id,
                address,
                bytes: self.bytes() as u32,
            },
            Control::Link(id),
        ])
    }

    /// The client starts at the resource origin. Transfer only its rows
    /// into a tightly packed guest buffer, even on a wider desktop.
    pub fn read(self, client: Region) -> Option<(frame::Control, usize)> {
        if !self.fits(client) || Self::resource(client) != FrameColor {
            return None;
        }
        let stride = client.width * 4;
        let command = frame::Control::Transfer {
            id: FrameColor as u32,
            width: client.width,
            height: client.height,
            stride,
            to_host: false,
        };
        Some((command, (stride * client.height) as usize))
    }
}

/// Origin-aligned rectangle in both targets, with tightly packed guest rows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Readback {
    width: u32,
    height: u32,
}

impl Readback {
    pub fn new(width: u32, height: u32) -> Option<Self> {
        ((1..=SIDE).contains(&width) && (1..=SIDE).contains(&height))
            .then_some(Self { width, height })
    }

    pub fn plane_bytes(self) -> usize {
        (self.width * self.height * 4) as usize
    }
}

/// One primary color/depth pair shared by every rendering client. Only
/// the owner of the last fenced write may continue or read it.
#[derive(Default)]
pub struct Target {
    serial: u32,
    current: Option<(u32, Readback)>,
}

impl Target {
    pub fn invalidate(&mut self) {
        self.current = None;
    }

    pub fn retire(&mut self, owner: u32) {
        if self.current.is_some_and(|(pid, _)| pid == owner) {
            self.invalidate();
        }
    }

    pub fn discard(&mut self, owner: u32, ticket: u32) -> bool {
        if self.serial != ticket || !self.current.is_some_and(|(pid, _)| pid == owner) {
            return false;
        }
        self.invalidate();
        true
    }

    pub fn matches(&self, owner: u32, ticket: u32, rect: Readback) -> bool {
        self.serial == ticket && self.current == Some((owner, rect))
    }

    pub fn take(&mut self, owner: u32, ticket: u32, rect: Readback) -> bool {
        self.current == Some((owner, rect)) && self.discard(owner, ticket)
    }

    /// A stale request leaves another client's target intact. After any
    /// attempted write, even a failed one, the previous ticket is spent.
    pub fn stage(
        &mut self,
        owner: u32,
        previous: u32,
        rect: Readback,
        draw: impl FnOnce(bool) -> Result<(), &'static str>,
    ) -> Result<Option<u32>, &'static str> {
        let Some(next) = self.serial.checked_add(1) else {
            return Ok(None);
        };
        if previous != 0 && !self.take(owner, previous, rect) {
            return Ok(None);
        }
        self.invalidate();
        draw(previous != 0)?;
        self.serial = next;
        self.current = Some((owner, rect));
        Ok(Some(next))
    }
}

#[derive(Clone, Copy)]
pub enum Op<'a> {
    Context,
    Create(Resource),
    CreateImage(Texture),
    CreateView(Texture),
    DropView(Texture),
    Upload(Texture, u32, u32, &'a [u8]),
    Backing(Resource, u64),
    Link(Resource),
    Pipeline,
    Draw(geometry::Draw<'a>),
    Stage(geometry::Draw<'a>, Option<[u32; 3]>),
    SecondDraw(geometry::Draw<'a>),
    MoveCursor(Resource, CursorMove<'a>),
    Blit(Resource, Region, Region, Option<&'a CursorMask>),
    PublishFrame(usize, Region, Region, Option<&'a CursorMask>),
    UploadGeometry(geometry::Streams<'a>),
    Scanout(bool),
    CursorSurface(bool),
    Read(Resource, Readback),
    Unlink(Resource),
    Detach(Resource),
    Free(Resource),
    Destroy,
}

impl Op<'_> {
    pub fn encode(self, ticket: u64, output: &mut [u32]) -> Option<usize> {
        self.encode_cached(ticket, output, &mut CursorCache::default())
    }

    /// The caller commits the candidate cursor state only after publishing
    /// the packet on the same queue. A device reset discards the cache.
    pub fn encode_cached(
        self,
        ticket: u64,
        output: &mut [u32],
        cursor: &mut CursorCache,
    ) -> Option<usize> {
        if ticket == 0 || output.len() < 24 {
            return None;
        }
        let (header, body) = output.split_at_mut(6);
        let (opcode, ctx, n) = match self {
            Self::Context => {
                body[..18].fill(0);
                body[0] = 6;
                body[2] = u32::from_le_bytes(*b"Dead");
                body[3] = u32::from_le_bytes(*b"OS\0\0");
                (0x200, CTX, 18)
            }
            Self::Create(_) | Self::CreateImage(_) => {
                let (resource, target, format, bind, w, h) = match self {
                    Self::Create(r @ (Color | SecondColor)) => (r, 2, BGRA, 2 | 8, SIDE, SIDE),
                    Self::Create(r @ (Depth | SecondDepth)) => (r, 2, Z32, 1, SIDE, SIDE),
                    Self::Create(Vertices) => (Vertices, 0, R8, 16, geometry::VBO_BYTES, 1),
                    Self::Create(CursorVertices) => (CursorVertices, 0, R8, 16, cursor::BYTES, 1),
                    Self::Create(Indices) => (Indices, 0, R8, 32, geometry::IBO_BYTES, 1),
                    Self::CreateImage(t) => (t.resource(), 2, texture::RGBA, 8, t.width, t.height),
                    _ => return None,
                };
                body[..12].copy_from_slice(&[
                    resource as u32,
                    target,
                    format,
                    bind,
                    w,
                    h,
                    1,
                    1,
                    if let Self::CreateImage(t) = self {
                        t.last()
                    } else {
                        0
                    },
                    0,
                    0,
                    0,
                ]);
                (0x204, 0, 12)
            }
            Self::Backing(resource, address) => {
                if !matches!(resource, Color | Depth | SecondColor)
                    || address == 0
                    || address % 4096 != 0
                {
                    return None;
                }
                address.checked_add(PLANE as u64)?;
                body[..6].copy_from_slice(&[
                    resource as u32,
                    1,
                    address as u32,
                    (address >> 32) as u32,
                    PLANE as u32,
                    0,
                ]);
                (0x106, 0, 6)
            }
            Self::Read(resource, rect) => {
                if !matches!(resource, Color | Depth | SecondColor) {
                    return None;
                }
                body[..12].copy_from_slice(&[
                    0,
                    0,
                    0,
                    rect.width,
                    rect.height,
                    1,
                    0,
                    0,
                    resource as u32,
                    0,
                    rect.width * 4,
                    0,
                ]);
                (0x206, CTX, 12)
            }
            Self::Link(r) | Self::Unlink(r) | Self::Detach(r) | Self::Free(r) => {
                body[..2].copy_from_slice(&[r as u32, 0]);
                match self {
                    Self::Link(_) => (0x202, CTX, 2),
                    Self::Unlink(_) => (0x203, CTX, 2),
                    Self::Detach(_) => (0x107, 0, 2),
                    _ => (0x102, 0, 2),
                }
            }
            Self::Scanout(link) => {
                body[..2].copy_from_slice(&[RESOURCE, 0]);
                (if link { 0x202 } else { 0x203 }, CTX, 2)
            }
            Self::Destroy => (0x201, CTX, 0),
            Self::Pipeline
            | Self::CursorSurface(_)
            | Self::Draw(_)
            | Self::Stage(..)
            | Self::SecondDraw(_)
            | Self::MoveCursor(..)
            | Self::Blit(..)
            | Self::PublishFrame(..)
            | Self::UploadGeometry(_)
            | Self::CreateView(_)
            | Self::DropView(_)
            | Self::Upload(..) => {
                let mut stream = Stream {
                    words: &mut body[2..],
                    cursor,
                    used: 0,
                };
                match self {
                    Self::CursorSurface(create) => stream.cursor_surface(create)?,
                    Self::CreateView(t) => stream.create_view(t)?,
                    Self::DropView(t) => stream.packet(3, 6, &[t.view()])?,
                    Self::Upload(t, level, y, data) => stream.upload(t, level, y, data)?,
                    Self::Draw(data) => stream.draw(data, Color, Some([0; 4]))?,
                    Self::Stage(data, rgb) => {
                        if rgb.is_some_and(|c| c.into_iter().any(|v| v > ONE)) {
                            return None;
                        }
                        stream.draw(data, Color, rgb.map(|[r, g, b]| [r, g, b, ONE]))?;
                    }
                    Self::SecondDraw(data) => {
                        // Each submission leaves the shared context with its
                        // primary framebuffer bound, whichever runs first.
                        stream.packet(5, 0, &[1, 67, 66])?;
                        stream.draw(data, SecondColor, Some([0; 4]))?;
                        stream.packet(5, 0, &[1, 2, 1])?;
                    }
                    Self::MoveCursor(src, motion) => motion.encode(&mut stream, src)?,
                    Self::Blit(src, dst, screen, mask) => stream.blit(src, dst, screen, mask)?,
                    Self::PublishFrame(slot, dst, screen, mask) => {
                        stream.publish_frame(slot, dst, screen, mask)?
                    }
                    Self::UploadGeometry(data) => stream.write_streams(data)?,
                    _ => stream.pipeline()?,
                }
                let n = stream.used;
                body[0] = (n * 4) as u32;
                body[1] = 0;
                (SUBMIT_3D, CTX, n + 2)
            }
        };
        header.copy_from_slice(&[opcode, 1, ticket as u32, (ticket >> 32) as u32, ctx, 0]);
        Some(6 + n)
    }
}

struct Stream<'a> {
    cursor: &'a mut CursorCache,
    words: &'a mut [u32],
    used: usize,
}
impl Stream<'_> {
    fn put(&mut self, data: &[u32]) -> Option<()> {
        let end = self.used.checked_add(data.len())?;
        self.words.get_mut(self.used..end)?.copy_from_slice(data);
        self.used = end;
        Some(())
    }
    fn packet(&mut self, cmd: u32, object: u32, data: &[u32]) -> Option<()> {
        self.put(&[cmd | object << 8 | (data.len() as u32) << 16])?;
        self.put(data)
    }
    fn state(&mut self, object: u32, params: &[u32]) -> Option<()> {
        self.packet(1, object, params)?;
        self.packet(2, object, &[params[0]])
    }
    fn shader(&mut self, id: u32, stage: u32, source: &[u8]) -> Option<()> {
        let size = source.len().div_ceil(4);
        self.put(&[
            1 | 4 << 8 | ((5 + size) as u32) << 16,
            id,
            stage,
            source.len() as u32,
            512,
            0,
        ])?;
        for bytes in source.chunks(4) {
            let mut word = [0; 4];
            word[..bytes.len()].copy_from_slice(bytes);
            self.put(&[u32::from_le_bytes(word)])?;
        }
        self.packet(31, 0, &[id, stage])
    }

    fn pipeline(&mut self) -> Option<()> {
        self.packet(1, 8, &[1, Color as u32, BGRA, 0, 0])?;
        self.packet(1, 8, &[2, Depth as u32, Z32, 0, 0])?;
        self.packet(1, 8, &[66, SecondColor as u32, BGRA, 0, 0])?;
        self.packet(1, 8, &[67, SecondDepth as u32, Z32, 0, 0])?;
        self.packet(5, 0, &[1, 2, 1])?;
        // RGBA writes, pixel centers at half-integers, LESS with depth writes.
        self.state(1, &[3, 0, 0, 15 << 27, 0, 0, 0, 0, 0, 0, 0])?;
        self.state(2, &[4, 2 | 1 << 29, ONE, 0, 0, ONE, 0, 0, 0])?;
        self.state(3, &[5, 7, 0, 0, 0])?;
        self.state(5, &[6, 0, 0, 0, FLOAT4, 16, 0, 0, FLOAT4])?;
        const HALF: u32 = 0x3f000000;
        const SCALE: u32 = 0x43800000; // 256.0
        const _: () = assert!(SIDE == 512);
        self.packet(4, 0, &[0, SCALE, SCALE, HALF, SCALE, SCALE, HALF])?;
        self.texture_pipeline()?;
        self.lighting_pipeline()?;
        self.shader(7,0,b"VERT\nDCL IN[0..1]\nDCL OUT[0], POSITION\nDCL OUT[1], GENERIC[0]\nMOV OUT[0], IN[0]\nMOV OUT[1], IN[1]\nEND\n\0")?;
        // Quantize the interpolated color before the host's UNORM store.
        // Some hosts turn an exact 0.5 into 127 on this path.
        self.shader(
            8,
            1,
            b"FRAG
DCL IN[0], GENERIC[0], PERSPECTIVE
DCL OUT[0], COLOR[0]
DCL TEMP[0]
IMM[0] FLT32 {255.0, 0.00392156862745, 0.0, 0.0}
MUL TEMP[0], IN[0], IMM[0].xxxx
ROUND TEMP[0], TEMP[0]
MUL OUT[0], TEMP[0], IMM[0].yyyy
END
\0",
        )
    }

    /// Keep a private copy for cursor erasure and desktop restoration.
    /// The primary color may still belong to an outstanding DXGI ticket.
    fn publish_frame(
        &mut self,
        slot: usize,
        dst: Region,
        screen: Region,
        mask: Option<&CursorMask>,
    ) -> Option<()> {
        if slot >= frame::SURFACES {
            return None;
        }
        Self::check_client(dst, screen)?;
        let color = Snapshot::resource(dst);
        // VIRGL_CCMD_RESOURCE_COPY_REGION. Both BGRA targets use the
        // same origin. Only the subsequent scanout blit reverses Y.
        self.packet(
            17,
            0,
            &[
                color as u32,
                0,
                0,
                0,
                0,
                frame::surface_resource(slot, false),
                0,
                0,
                0,
                0,
                dst.width,
                dst.height,
                1,
            ],
        )?;
        self.blit(color, dst, screen, mask)
    }

    fn blit(
        &mut self,
        src: Resource,
        dst: Region,
        screen: Region,
        mask: Option<&CursorMask>,
    ) -> Option<()> {
        let full = Region::full(dst.width, dst.height);
        Self::check_client(dst, screen)?;
        self.copy_color(src, dst, screen, full)?;
        if let Some(mask) = mask {
            self.cursor(dst, screen, mask)?;
        }
        Some(())
    }

    fn check_client(dst: Region, screen: Region) -> Option<()> {
        (Snapshot::for_screen(screen).fits(dst)
            && dst.x.checked_add(dst.width)? <= screen.width
            && dst.y.checked_add(dst.height)? <= screen.height)
            .then_some(())
    }

    // Both the full frame and cursor erase use a checked client-relative box.
    fn copy_color(
        &mut self,
        src: Resource,
        dst: Region,
        screen: Region,
        part: Region,
    ) -> Option<()> {
        match src {
            Color | SecondColor => {
                Readback::new(dst.width, dst.height)?;
            }
            FrameColor if Snapshot::resource(dst) == FrameColor => {}
            _ => return None,
        }
        let Region {
            x,
            y,
            width: w,
            height: h,
        } = part;
        // The scanout is Y_0_TOP, while the private color target stores
        // the top row at GL y=0. Reverse the source box for the blit.
        self.packet(
            16,
            0,
            &[
                15,
                0,
                0,
                RESOURCE,
                0,
                B8G8R8X8_UNORM,
                dst.x + x,
                screen.height - dst.y - y - h,
                0,
                w,
                h,
                1,
                src as u32,
                0,
                BGRA,
                x,
                y + h,
                0,
                w,
                h.wrapping_neg(),
                1,
            ],
        )
    }
}

/// Integer comparisons on IEEE-754 encodings keep the kernel FPU-free.
pub fn valid(data: &[u32]) -> bool {
    !data.is_empty()
        && data.len() <= TRIANGLE_VERTICES * 8
        && data.len() % 24 == 0
        && data.chunks_exact(8).all(|v| {
            // Positive clip W in [2^-16, 2^16] and already clipped XYZ.
            (0x3780_0000..=0x4780_0000).contains(&v[3])
                && v[..3].iter().all(|&x| x & 0x7fff_ffff <= v[3])
                && v[4..].iter().all(|&x| x <= ONE)
        })
}
