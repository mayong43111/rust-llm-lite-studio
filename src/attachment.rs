use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use gpui_kit::{Image, ImageFormat};
use image::{DynamicImage, ImageDecoder, ImageReader, RgbaImage, codecs::jpeg::JpegEncoder};
use serde::{Deserialize, Serialize};
use std::{
    io::Cursor,
    path::Path,
    sync::{Arc, OnceLock},
};

pub const LIMIT: usize = 3;
const MAX_BYTES: u64 = 20 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
pub struct Attachment {
    pub name: String,
    jpeg: String,
    #[serde(skip)]
    thumbnail: OnceLock<Result<Arc<Image>, String>>,
}

impl Attachment {
    pub fn open(path: &Path) -> Result<Self> {
        ensure!(
            path.metadata()?.len() <= MAX_BYTES,
            "单张图片不能超过 20 MB"
        );
        let reader = ImageReader::open(path)?.with_guessed_format()?;
        let mut decoder = reader
            .into_decoder()
            .context("请选择 PNG、JPEG 或 WebP 图片")?;
        let (w, h) = decoder.dimensions();
        ensure!(
            u64::from(w) * u64::from(h) <= 32_000_000 && decoder.total_bytes() <= 128 * 1024 * 1024,
            "图片分辨率过高，请先缩小图片"
        );
        let orientation = decoder.orientation()?;
        let mut image = DynamicImage::from_decoder(decoder)?;
        image.apply_orientation(orientation);
        Self::encode(
            path.file_name()
                .context("缺少文件名")?
                .to_string_lossy()
                .into_owned(),
            image,
        )
    }

    pub fn paste() -> Result<Self> {
        let data = arboard::Clipboard::new()?
            .get_image()
            .context("剪贴板中没有可读取的图片")?;
        ensure!(
            data.width.saturating_mul(data.height) <= 32_000_000,
            "剪贴板图片分辨率过高"
        );
        let rgba = RgbaImage::from_raw(
            data.width.try_into()?,
            data.height.try_into()?,
            data.bytes.into_owned(),
        )
        .context("剪贴板图片格式无效")?;
        Self::encode("剪贴板图片".into(), DynamicImage::ImageRgba8(rgba))
    }

    fn encode(name: String, mut image: DynamicImage) -> Result<Self> {
        ensure!(image.width() > 0 && image.height() > 0, "图片尺寸无效");
        if image.width().max(image.height()) > 1536 {
            image = image.thumbnail(1536, 1536);
        }
        let mut rgb = image.to_rgb8();
        if image.color().has_alpha() {
            for (pixel, rgba) in rgb.pixels_mut().zip(image.to_rgba8().pixels()) {
                for channel in &mut pixel.0 {
                    *channel = (255 - (255 - u16::from(*channel)) * u16::from(rgba[3]) / 255) as u8;
                }
            }
        }
        let mut bytes = Vec::new();
        JpegEncoder::new_with_quality(&mut bytes, 90).encode_image(&rgb)?;
        Ok(Self {
            name,
            jpeg: STANDARD.encode(bytes),
            thumbnail: OnceLock::new(),
        })
    }

    pub fn data_url(&self) -> String {
        format!("data:image/jpeg;base64,{}", self.jpeg)
    }

    fn decode(&self) -> Result<Arc<Image>> {
        let bytes = STANDARD.decode(&self.jpeg)?;
        let reader = ImageReader::with_format(Cursor::new(&bytes), image::ImageFormat::Jpeg);
        let (w, h) = reader.into_dimensions()?;
        ensure!(w.max(h) <= 1536, "无效的会话图片尺寸");
        Ok(Arc::new(Image::from_bytes(ImageFormat::Jpeg, bytes)))
    }

    pub fn image(&self) -> Result<Arc<Image>, String> {
        self.thumbnail
            .get_or_init(|| self.decode().map_err(|e| format!("{e:#}")))
            .clone()
    }
}
