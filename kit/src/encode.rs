//! Turns points into the files that pictures are kept in.

use crate::Pixels;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::{CreateStreamOnHGlobal, IPropertyBag2, PROPBAG2};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IStream, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{Error, GUID, PWSTR, Result, w};

impl Pixels {
    /// Quality goes from 0 to 1.
    pub fn jpeg(&self, quality: f32) -> Result<Vec<u8>> { encode(self, &GUID_ContainerFormatJpeg, Some(quality)) }
    pub fn png(&self) -> Result<Vec<u8>> { encode(self, &GUID_ContainerFormatPng, None) }
}

fn encode(picture: &Pixels, kind: &GUID, quality: Option<f32>) -> Result<Vec<u8>> {
    // SAFETY: every pointer is to something that lives until the call returns.
    unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream: IStream = CreateStreamOnHGlobal(Default::default(), true)?;
        let encoder = factory.CreateEncoder(kind, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let (mut frame, mut options): (Option<IWICBitmapFrameEncode>, Option<IPropertyBag2>) = (None, None);
        encoder.CreateNewFrame(&mut frame, &mut options)?;
        let frame = frame.ok_or_else(Error::empty)?;
        if let (Some(quality), Some(options)) = (quality, &options) {
            let name = PROPBAG2 { pstrName: PWSTR(w!("ImageQuality").as_ptr().cast_mut()), ..Default::default() };
            options.Write(1, &name, &VARIANT::from(quality))?;
        }
        frame.Initialize(options.as_ref())?;
        let source = factory.CreateBitmapFromMemory(picture.w, picture.h, &GUID_WICPixelFormat32bppBGR, picture.w * 4, &picture.data)?;
        frame.SetSize(picture.w, picture.h)?;
        frame.SetPixelFormat(&mut GUID_WICPixelFormat24bppBGR.clone())?;
        frame.WriteSource(&source, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()?;
        let mut about = STATSTG::default();
        stream.Stat(&mut about, STATFLAG_NONAME)?;
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut data = vec![0u8; about.cbSize as usize];
        let mut read = 0;
        stream.Read(data.as_mut_ptr().cast(), data.len() as u32, Some(&mut read)).ok()?;
        data.truncate(read as usize);
        Ok(data)
    }
}
