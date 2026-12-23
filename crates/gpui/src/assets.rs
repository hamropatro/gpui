use crate::{DevicePixels, Pixels, Result, SharedString, Size, size};
use smallvec::SmallVec;

use image::{Delay, Frame};
use std::{
    borrow::Cow,
    fmt,
    hash::Hash,
    sync::atomic::{AtomicUsize, Ordering::SeqCst},
};

/// A source of assets for this app to use.
pub trait AssetSource: 'static + Send + Sync {
    /// Load the given asset from the source path.
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>>;

    /// List the assets at the given path.
    fn list(&self, path: &str) -> Result<Vec<SharedString>>;
}

impl AssetSource for () {
    fn load(&self, _path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(None)
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(vec![])
    }
}

/// A unique identifier for the image cache
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct ImageId(pub usize);

#[derive(PartialEq, Eq, Hash, Clone)]
#[expect(missing_docs)]
pub struct RenderImageParams {
    pub image_id: ImageId,
    pub frame_index: usize,
}

/// A cached and processed image, in BGRA format
pub struct RenderImage {
    /// The ID associated with this image
    pub id: ImageId,
    /// The scale factor of this image on render.
    pub(crate) scale_factor: f32,
    /// yeti: per-frame dimensions cached so `hollow()` can drop CPU pixel buffers while
    /// keeping `size()`, `frame_count()`, and `drop_image()` working.
    sizes: SmallVec<[Size<DevicePixels>; 1]>,
    /// yeti: per-frame delays cached so `hollow()` preserves frame timing metadata.
    delays: SmallVec<[Delay; 1]>,
    data: SmallVec<[Frame; 1]>,
}

impl PartialEq for RenderImage {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for RenderImage {}

impl RenderImage {
    /// Create a new image from the given data.
    pub fn new(data: impl Into<SmallVec<[Frame; 1]>>) -> Self {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        let data: SmallVec<[Frame; 1]> = data.into();
        let sizes = data
            .iter()
            .map(|frame| {
                let (width, height) = frame.buffer().dimensions();
                size(width.into(), height.into())
            })
            .collect();
        let delays = data.iter().map(|frame| frame.delay()).collect();

        Self {
            id: ImageId(NEXT_ID.fetch_add(1, SeqCst)),
            scale_factor: 1.0,
            sizes,
            delays,
            data,
        }
    }

    /// yeti: return a metadata-only shell with the same `ImageId` and dimensions, dropping
    /// the CPU-side BGRA pixel buffers once they have been uploaded to the GPU sprite atlas
    /// (from quiet.md). Callers should only hollow single-frame images (or once all frames
    /// `0..frame_count()` are uploaded) and avoid hollowing images shared across multiple open
    /// windows unless uploaded to every window's atlas.
    pub fn hollow(&self) -> Self {
        Self {
            id: self.id,
            scale_factor: self.scale_factor,
            sizes: self.sizes.clone(),
            delays: self.delays.clone(),
            data: SmallVec::new(),
        }
    }

    /// yeti: whether CPU-side pixel buffers have been dropped via [`Self::hollow`].
    pub fn is_hollow(&self) -> bool {
        self.data.is_empty() && !self.sizes.is_empty()
    }

    /// Set the scale factor for this image.
    /// Use this when the image was rendered at a higher resolution (e.g., 2x for Retina displays).
    pub fn with_scale_factor(mut self, scale_factor: f32) -> Self {
        self.scale_factor = scale_factor;
        self
    }

    /// Convert this image into a byte slice.
    pub fn as_bytes(&self, frame_index: usize) -> Option<&[u8]> {
        self.data
            .get(frame_index)
            .map(|frame| frame.buffer().as_raw().as_slice())
    }

    /// Get the size of this image, in pixels.
    pub fn size(&self, frame_index: usize) -> Size<DevicePixels> {
        self.sizes[frame_index]
    }

    /// Get the size of this image, in pixels for display, adjusted for the scale factor.
    pub(crate) fn render_size(&self, frame_index: usize) -> Size<Pixels> {
        self.size(frame_index)
            .map(|v| (v.0 as f32 / self.scale_factor).into())
    }

    /// Get the delay of this frame from the previous
    pub fn delay(&self, frame_index: usize) -> Delay {
        self.delays[frame_index]
    }

    /// Get the number of frames for this image.
    pub fn frame_count(&self) -> usize {
        self.sizes.len()
    }
}

impl fmt::Debug for RenderImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImageData")
            .field("id", &self.id)
            .field("size", &self.sizes.first().copied())
            .field("hollow", &self.is_hollow())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::RgbaImage;

    #[test]
    fn render_image_hollow_keeps_metadata_and_drops_bytes() {
        let buf = RgbaImage::from_pixel(32, 16, image::Rgba([1, 2, 3, 255]));
        let img = RenderImage::new(SmallVec::from_buf([Frame::new(buf)])).with_scale_factor(2.0);
        assert!(!img.is_hollow());
        assert!(img.as_bytes(0).is_some());

        let hollow = img.hollow();
        assert_eq!(hollow.id, img.id);
        assert!(hollow.is_hollow());
        assert_eq!(hollow.frame_count(), 1);
        assert_eq!(hollow.size(0), size(DevicePixels(32), DevicePixels(16)));
        assert!(hollow.as_bytes(0).is_none());
    }
}
