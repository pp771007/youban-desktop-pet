//! 把桌寵包的圖解碼成 Direct2D 點陣圖（怎麼清殘影、裁切、算大小在 `petsim::sheet`）。
//! 記憶體裡只留顯示大小的圖（`docs/pet-pack-spec.md` 第 5 節）。

use std::path::Path;

use petkit::pack::PetPack;
use petsim::sheet::{self, BYTES_PER_PIXEL, Bounds, clean_and_bound};
use windows::Win32::Foundation::HGLOBAL;
use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE};
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap, ID2D1RenderTarget};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject,
};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::{CreateStreamOnHGlobal, GetHGlobalFromStream};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Com::{IStream, STREAM_SEEK_CUR};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO};
use windows::core::{HSTRING, Interface, Result};

pub type SpriteSet = sheet::SpriteSet<ID2D1Bitmap>;
type Trimmed = sheet::Trimmed<IWICBitmap>;

pub struct Wic {
    factory: IWICImagingFactory,
}

impl Wic {
    pub fn new() -> Result<Self> {
        let factory =
            unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
        Ok(Self { factory })
    }

    /// 解碼成預乘透明度的 BGRA，清殘影，回傳角色外框。
    fn load_trimmed(&self, path: &Path) -> Result<Trimmed> {
        unsafe {
            let decoder = self.factory.CreateDecoderFromFilename(
                &HSTRING::from(path.as_os_str()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )?;
            let frame = decoder.GetFrame(0)?;
            let converter = self.factory.CreateFormatConverter()?;
            converter.Initialize(
                &frame,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )?;
            let bitmap = self
                .factory
                .CreateBitmapFromSource(&converter, WICBitmapCacheOnLoad)?;
            let (mut w, mut h) = (0, 0);
            bitmap.GetSize(&mut w, &mut h)?;
            let full = WICRect {
                X: 0,
                Y: 0,
                Width: w as i32,
                Height: h as i32,
            };
            let found = {
                let lock =
                    bitmap.Lock(&full, (WICBitmapLockRead.0 | WICBitmapLockWrite.0) as u32)?;
                let stride = lock.GetStride()?;
                let mut size = 0;
                let mut ptr = std::ptr::null_mut();
                lock.GetDataPointer(&mut size, &mut ptr)?;
                let pixels = std::slice::from_raw_parts_mut(ptr, size as usize);
                clean_and_bound(pixels, w, h, stride)
            };
            Ok(Trimmed::new(bitmap, (w, h), found))
        }
    }

    fn scaled(&self, t: &Trimmed, width: u32, height: u32) -> Result<IWICBitmapScaler> {
        unsafe {
            let Bounds {
                x,
                y,
                width: w,
                height: h,
            } = t.bounds;
            let clipper = self.factory.CreateBitmapClipper()?;
            clipper.Initialize(
                &t.image,
                &WICRect {
                    X: x as i32,
                    Y: y as i32,
                    Width: w as i32,
                    Height: h as i32,
                },
            )?;
            let scaler = self.factory.CreateBitmapScaler()?;
            scaler.Initialize(
                &clipper,
                width.max(1),
                height.max(1),
                WICBitmapInterpolationModeHighQualityCubic,
            )?;
            Ok(scaler)
        }
    }

    /// 載入整隻桌寵，縮成 `base_height`（實體像素）為站姿身高的大小。
    pub fn load_pet(
        &self,
        pack: &PetPack,
        rt: &ID2D1RenderTarget,
        base_height: f32,
        dpi: u32,
    ) -> Result<SpriteSet> {
        SpriteSet::load(
            pack,
            base_height,
            dpi,
            |path| self.load_trimmed(path),
            |t, w, h| unsafe { rt.CreateBitmapFromWicBitmap(&self.scaled(t, w, h)?, None) },
        )
    }

    /// 解碼編進執行檔的 PNG，縮到長邊 `max_side`（實體像素）：回傳（點陣圖, 寬, 高）。
    pub fn load_embedded(
        &self,
        png: &[u8],
        rt: &ID2D1RenderTarget,
        max_side: f32,
    ) -> Result<(ID2D1Bitmap, f32, f32)> {
        unsafe {
            let stream = self.factory.CreateStream()?;
            stream.InitializeFromMemory(png)?;
            let decoder = self.factory.CreateDecoderFromStream(
                &stream,
                std::ptr::null(),
                WICDecodeMetadataCacheOnDemand,
            )?;
            self.shrink(&decoder, rt, max_side)
        }
    }

    /// 同 `load_embedded`，讀檔案（右鍵選單上的桌寵小圖）。
    pub fn load_file(
        &self,
        path: &Path,
        rt: &ID2D1RenderTarget,
        max_side: f32,
    ) -> Result<(ID2D1Bitmap, f32, f32)> {
        unsafe {
            let decoder = self.factory.CreateDecoderFromFilename(
                &HSTRING::from(path.as_os_str()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )?;
            self.shrink(&decoder, rt, max_side)
        }
    }

    fn shrink(
        &self,
        decoder: &IWICBitmapDecoder,
        rt: &ID2D1RenderTarget,
        max_side: f32,
    ) -> Result<(ID2D1Bitmap, f32, f32)> {
        unsafe {
            let frame = decoder.GetFrame(0)?;
            let converter = self.factory.CreateFormatConverter()?;
            converter.Initialize(
                &frame,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )?;
            let (mut w, mut h) = (0, 0);
            converter.GetSize(&mut w, &mut h)?;
            let scale = max_side / w.max(h).max(1) as f32;
            let (sw, sh) = (
                ((w as f32 * scale).round() as u32).max(1),
                ((h as f32 * scale).round() as u32).max(1),
            );
            let scaler = self.factory.CreateBitmapScaler()?;
            scaler.Initialize(
                &converter,
                sw,
                sh,
                WICBitmapInterpolationModeHighQualityCubic,
            )?;
            Ok((
                rt.CreateBitmapFromWicBitmap(&scaler, None)?,
                sw as f32,
                sh as f32,
            ))
        }
    }

    /// 整張解碼成預乘 BGRA（切圖工具用）：回傳（寬, 高, 像素）。
    pub fn decode_premultiplied(&self, path: &Path) -> Result<(usize, usize, Vec<u8>)> {
        unsafe {
            let decoder = self.factory.CreateDecoderFromFilename(
                &HSTRING::from(path.as_os_str()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )?;
            let frame = decoder.GetFrame(0)?;
            let converter = self.factory.CreateFormatConverter()?;
            converter.Initialize(
                &frame,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )?;
            let (mut w, mut h) = (0, 0);
            converter.GetSize(&mut w, &mut h)?;
            let mut buf = vec![0u8; (w * h * BYTES_PER_PIXEL) as usize];
            converter.CopyPixels(std::ptr::null(), w * BYTES_PER_PIXEL, &mut buf)?;
            Ok((w as usize, h as usize, buf))
        }
    }

    /// 把預乘 BGRA 的像素存成 PNG（截圖工具、區域截圖存檔用）。
    pub fn save_png(&self, path: &Path, width: u32, height: u32, pixels: &[u8]) -> Result<()> {
        unsafe {
            let stream = self.factory.CreateStream()?;
            stream.InitializeFromFilename(&HSTRING::from(path.as_os_str()), GENERIC_WRITE.0)?;
            self.encode_png(&stream.cast()?, width, height, pixels)
        }
    }

    /// 同 `save_png`，但編成記憶體裡的 PNG（放進剪貼簿用）。
    pub fn png_bytes(&self, width: u32, height: u32, pixels: &[u8]) -> Result<Vec<u8>> {
        unsafe {
            let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
            self.encode_png(&stream, width, height, pixels)?;
            let mem = GetHGlobalFromStream(&stream)?;
            let size = GlobalSize(mem);
            let p = GlobalLock(mem) as *const u8;
            if p.is_null() {
                return Err(windows::core::Error::from_thread());
            }
            // 串流配的記憶體可能比寫進去的大：照目前的位置（寫到哪）截。
            let mut pos = 0u64;
            stream.Seek(0, STREAM_SEEK_CUR, Some(&mut pos))?;
            let bytes = std::slice::from_raw_parts(p, (pos as usize).min(size)).to_vec();
            let _ = GlobalUnlock(mem);
            Ok(bytes)
        }
    }

    unsafe fn encode_png(
        &self,
        stream: &IStream,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<()> {
        unsafe {
            let bitmap = self.factory.CreateBitmapFromMemory(
                width,
                height,
                &GUID_WICPixelFormat32bppPBGRA,
                width * BYTES_PER_PIXEL,
                pixels,
            )?;
            let encoder = self
                .factory
                .CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            encoder.Initialize(stream, WICBitmapEncoderNoCache)?;
            let mut frame = None;
            let mut props = None;
            encoder.CreateNewFrame(&mut frame, &mut props)?;
            let frame = frame.expect("CreateNewFrame returns a frame");
            frame.Initialize(props.as_ref())?;
            frame.WriteSource(&bitmap, std::ptr::null())?;
            frame.Commit()?;
            encoder.Commit()
        }
    }

    /// 用站姿圖做托盤圖示。
    pub fn make_icon(&self, path: &Path, size: u32) -> Result<HICON> {
        let t = self.load_trimmed(path)?;
        let scale = size as f32 / t.bounds.width.max(t.bounds.height).max(1) as f32;
        let w = ((t.bounds.width as f32 * scale).round() as u32).clamp(1, size);
        let h = ((t.bounds.height as f32 * scale).round() as u32).clamp(1, size);
        unsafe {
            // 圖示要「未預乘」的 BGRA。
            let scaler = self.scaled(&t, w, h)?;
            let converter = self.factory.CreateFormatConverter()?;
            converter.Initialize(
                &scaler,
                &GUID_WICPixelFormat32bppBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )?;
            let stride = size * BYTES_PER_PIXEL;
            let mut buf = vec![0u8; (stride * size) as usize];
            let ox = (size - w) / 2;
            let oy = size - h;
            let offset = (oy * stride + ox * BYTES_PER_PIXEL) as usize;
            converter.CopyPixels(std::ptr::null(), stride, &mut buf[offset..])?;

            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: size as i32,
                    biHeight: -(size as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let color = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)?;
            std::ptr::copy_nonoverlapping(buf.as_ptr(), bits as *mut u8, buf.len());
            let mask = CreateBitmap(size as i32, size as i32, 1, 1, None);
            let info = ICONINFO {
                fIcon: true.into(),
                xHotspot: 0,
                yHotspot: 0,
                hbmMask: mask,
                hbmColor: color,
            };
            let icon = CreateIconIndirect(&info);
            let _ = DeleteObject(color.into());
            let _ = DeleteObject(mask.into());
            icon
        }
    }
}
