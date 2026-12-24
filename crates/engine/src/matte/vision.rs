//! The person cut-out that is part of macOS: Vision's person segmentation, asked from Rust the way the face finder is ([`crate::layouts::vision`]).
//!
//! Nothing ships for it and nothing is fetched: it is a system framework (macOS 12 and later, which is the oldest the app runs on). It is asked at its
//! best quality, which keeps hair and fingers, and one request is kept for all the frames of a clip: Vision holds on to the masks before, which is what
//! keeps the edge steady from frame to frame.

use std::ptr::NonNull;

use anyhow::{anyhow, Result};
use objc2::rc::{autoreleasepool, Retained};
use objc2::AnyThread;
use objc2_core_foundation::CFRetained;
use objc2_core_video::{
    kCVPixelFormatType_32BGRA, kCVPixelFormatType_OneComponent8, kCVReturnSuccess, CVPixelBuffer,
    CVPixelBufferCreate, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow,
    CVPixelBufferGetHeight, CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress,
    CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
};
use objc2_foundation::{NSArray, NSDictionary};
use objc2_vision::{
    VNGeneratePersonSegmentationRequest, VNGeneratePersonSegmentationRequestQualityLevel,
    VNImageRequestHandler, VNRequest,
};

/// Cuts the people out of pictures of one size, one after the other.
pub struct Segmenter {
    request: Retained<VNGeneratePersonSegmentationRequest>,
    /// The picture Vision is shown, filled again for each frame.
    buffer: CFRetained<CVPixelBuffer>,
    width: usize,
    height: usize,
    /// How long Vision itself has taken so far, of all the time a matte takes.
    asked: std::cell::Cell<std::time::Duration>,
}

impl Segmenter {
    pub fn new(width: usize, height: usize) -> Result<Self> {
        let request = unsafe { VNGeneratePersonSegmentationRequest::new() };
        unsafe {
            request.setQualityLevel(VNGeneratePersonSegmentationRequestQualityLevel::Accurate);
            request.setOutputPixelFormat(kCVPixelFormatType_OneComponent8);
        }
        let mut made: *mut CVPixelBuffer = std::ptr::null_mut();
        let status = unsafe {
            CVPixelBufferCreate(
                None,
                width,
                height,
                kCVPixelFormatType_32BGRA,
                None,
                NonNull::from(&mut made),
            )
        };
        let Some(made) = NonNull::new(made).filter(|_| status == kCVReturnSuccess) else {
            return Err(anyhow!("a picture for Vision could not be made ({status})"));
        };
        // SAFETY: `CVPixelBufferCreate` follows the Create rule: the buffer comes with one reference, which is this one's to give back.
        Ok(Self {
            request,
            buffer: unsafe { CFRetained::from_raw(made) },
            width,
            height,
            asked: Default::default(),
        })
    }
}

impl super::Segment for Segmenter {
    /// How long Vision itself has taken for the pictures so far.
    fn asked(&self) -> std::time::Duration {
        self.asked.get()
    }

    fn matte(&self, bgra: &[u8], out: &mut [u8]) -> Result<()> {
        assert_eq!(bgra.len(), self.width * self.height * 4);
        assert_eq!(out.len(), self.width * self.height);
        let flags = CVPixelBufferLockFlags::empty();
        if unsafe { CVPixelBufferLockBaseAddress(&self.buffer, flags) } != kCVReturnSuccess {
            return Err(anyhow!("a picture for Vision could not be filled"));
        }
        let base = CVPixelBufferGetBaseAddress(&self.buffer).cast::<u8>();
        let row = CVPixelBufferGetBytesPerRow(&self.buffer);
        for y in 0..self.height {
            // SAFETY: the buffer is locked and `row` bytes long for each of `height` rows, each at least `width` pixels of four bytes.
            let to = unsafe { std::slice::from_raw_parts_mut(base.add(y * row), self.width * 4) };
            to.copy_from_slice(&bgra[y * self.width * 4..(y + 1) * self.width * 4]);
        }
        unsafe { CVPixelBufferUnlockBaseAddress(&self.buffer, flags) };
        autoreleasepool(|_| {
            let handler = unsafe {
                VNImageRequestHandler::initWithCVPixelBuffer_options(
                    VNImageRequestHandler::alloc(),
                    &self.buffer,
                    &NSDictionary::new(),
                )
            };
            let request: Retained<VNRequest> = Retained::into_super(Retained::into_super(
                Retained::into_super(self.request.clone()),
            ));
            let began = std::time::Instant::now();
            handler
                .performRequests_error(&NSArray::from_retained_slice(&[request]))
                .map_err(|error| anyhow!("Vision could not cut the person out: {error:?}"))?;
            self.asked.set(self.asked.get() + began.elapsed());
            let Some(found) = (unsafe { self.request.results() }).and_then(|all| all.firstObject())
            else {
                out.fill(0);
                return Ok(());
            };
            // (The mask belongs to the result, which the pool keeps until this closure ends: it is read here and nowhere later.)
            let mask = unsafe { found.pixelBuffer() };
            let read = CVPixelBufferLockFlags::ReadOnly;
            if unsafe { CVPixelBufferLockBaseAddress(&mask, read) } != kCVReturnSuccess {
                return Err(anyhow!("Vision's cut-out could not be read"));
            }
            let (wide, high, stride) = (
                CVPixelBufferGetWidth(&mask),
                CVPixelBufferGetHeight(&mask),
                CVPixelBufferGetBytesPerRow(&mask),
            );
            // SAFETY: the mask is locked, one byte a pixel, `stride` bytes for each of `high` rows.
            let pixels = unsafe {
                std::slice::from_raw_parts(
                    CVPixelBufferGetBaseAddress(&mask).cast::<u8>(),
                    stride * high,
                )
            };
            shrink(pixels, (wide, high, stride), out, (self.width, self.height));
            unsafe { CVPixelBufferUnlockBaseAddress(&mask, read) };
            Ok(())
        })
    }
}

/// A grey picture (`wide` x `high`, `stride` bytes a row) brought to `width` x `height`: each pixel is the mean of the box of the bigger picture it covers,
/// or the nearest pixel of a smaller one.
pub(super) fn shrink(
    from: &[u8],
    (wide, high, stride): (usize, usize, usize),
    out: &mut [u8],
    (width, height): (usize, usize),
) {
    let columns: Vec<(usize, usize)> = (0..width)
        .map(|x| {
            let a = x * wide / width;
            (a, ((x + 1) * wide / width).max(a + 1).min(wide))
        })
        .collect();
    for y in 0..height {
        let top = y * high / height;
        let bottom = ((y + 1) * high / height).max(top + 1).min(high);
        for (x, &(left, right)) in columns.iter().enumerate() {
            let mut sum = 0u32;
            for row in top..bottom {
                sum += from[row * stride + left..row * stride + right]
                    .iter()
                    .map(|&value| u32::from(value))
                    .sum::<u32>();
            }
            let count = ((bottom - top) * (right - left)) as u32;
            out[y * width + x] = ((sum + count / 2) / count) as u8;
        }
    }
}
