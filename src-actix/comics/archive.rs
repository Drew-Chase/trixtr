//! Reading comics: one interface over ZIP (CBZ), RAR (CBR) and PDF.
//!
//! The format comes from the file's first bytes, since many `.cbr` files are
//! really ZIPs. Everything in here treats the file as hostile: names inside
//! archives are only ever compared, sizes are capped, and a parser that
//! panics counts as a broken file.

use std::cmp::Ordering;
use std::fs::File;
use std::io::{Cursor, Read};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use rars::{ArchiveReadOptions, ArchiveReader};

/// Archives with more entries than this are refused.
const MAX_ENTRIES: usize = 20_000;
/// Most bytes one page may unpack to.
const MAX_PAGE_BYTES: u64 = 128 * 1024 * 1024;
/// Most bytes a solid archive may unpack to in all.
const MAX_TOTAL_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const MAX_PDF_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Most pixels on a side of an image that is decoded.
pub const MAX_SIDE: u32 = 20_000;
/// Length of the long side PDF pages are drawn at.
const PDF_SIDE: f32 = 2600.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Zip,
    Rar,
    Pdf,
    SevenZip,
    Other,
}

impl Kind {
    /// The extension a comic of this kind should have.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Zip => "cbz",
            Self::Rar => "cbr",
            Self::Pdf => "pdf",
            Self::SevenZip => "cb7",
            Self::Other => "other",
        }
    }
}

/// What a file is, by its first bytes.
pub fn sniff(path: &Path) -> std::io::Result<Kind> {
    let mut head = Vec::with_capacity(1024);
    File::open(path)?.take(1024).read_to_end(&mut head)?;
    Ok(sniff_bytes(&head))
}

fn sniff_bytes(head: &[u8]) -> Kind {
    if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        Kind::Zip
    } else if head.starts_with(b"Rar!\x1a\x07") || head.starts_with(b"RE~^") {
        Kind::Rar
    } else if head.windows(5).any(|w| w == b"%PDF-") {
        Kind::Pdf
    } else if head.starts_with(b"7z\xbc\xaf\x27\x1c") {
        Kind::SevenZip
    } else {
        Kind::Other
    }
}

/// The type of an image, by its first bytes.
pub fn image_type(data: &[u8]) -> Option<&'static str> {
    Some(match data {
        [0xff, 0xd8, 0xff, ..] => "image/jpeg",
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [b'G', b'I', b'F', b'8', ..] => "image/gif",
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => "image/webp",
        [b'B', b'M', ..] => "image/bmp",
        [_, _, _, _, b'f', b't', b'y', b'p', b'a', b'v', b'i', ..] => "image/avif",
        _ => return None,
    })
}

#[derive(Debug, thiserror::Error)]
pub enum ComicError {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("it is encrypted")]
    Encrypted,
    #[error("there are no pages in it")]
    Empty,
    #[error("this kind of file can't be read")]
    Unsupported,
    #[error("there is no page {0}")]
    NoPage(usize),
    #[error("{0}")]
    Broken(String),
}

type Result<T> = std::result::Result<T, ComicError>;

fn broken(e: impl std::fmt::Display) -> ComicError {
    ComicError::Broken(e.to_string())
}

fn rar_error(e: rars::Error) -> ComicError {
    match e.kind() {
        rars::ErrorKind::PasswordRequired | rars::ErrorKind::BadPassword => ComicError::Encrypted,
        _ => broken(e),
    }
}

/// Parsers of hostile files may panic on them; that is a broken file too.
fn guarded<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(f))
        .unwrap_or_else(|_| Err(ComicError::Broken("the file is damaged".into())))
}

/// Compare names as people do: `page 2` before `page 10`, whatever the case.
pub fn natural(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let digits = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut s = String::new();
                    while let Some(c) = it.next_if(char::is_ascii_digit) {
                        s.push(c);
                    }
                    s.trim_start_matches('0').to_string()
                };
                let (x, y) = (digits(&mut a), digits(&mut b));
                let order = x.len().cmp(&y.len()).then_with(|| x.cmp(&y));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(x), Some(y)) => {
                let order = x.to_lowercase().cmp(y.to_lowercase());
                if order != Ordering::Equal {
                    return order;
                }
                a.next();
                b.next();
            }
        }
    }
}

/// Whether an entry's name says it is a page.
fn is_page(name: &str) -> bool {
    let name = name.replace('\\', "/").to_lowercase();
    let file = name.rsplit('/').next().unwrap_or_default();
    !name.split('/').any(|part| part == "__macosx")
        && !file.starts_with('.')
        && file.rsplit_once('.').is_some_and(|(_, ext)| {
            matches!(
                ext,
                "jpg" | "jpeg" | "jpe" | "png" | "gif" | "webp" | "bmp" | "avif"
            )
        })
}

fn is_info(name: &str) -> bool {
    name.replace('\\', "/")
        .rsplit('/')
        .next()
        .is_some_and(|n| n.eq_ignore_ascii_case("comicinfo.xml"))
}

/// An opened comic: its pages in order.
pub struct Comic {
    pub kind: Kind,
    /// RAR archives where a page can only be read through those before it.
    pub solid: bool,
    path: PathBuf,
    /// Each page's place in the archive.
    entries: Vec<usize>,
    info: Option<usize>,
}

impl Comic {
    pub fn open(path: &Path) -> Result<Self> {
        let kind = sniff(path)?;
        let (mut entries, info, solid) = guarded(|| match kind {
            Kind::Zip => list_zip(path),
            Kind::Rar => list_rar(path),
            Kind::Pdf => list_pdf(path),
            Kind::SevenZip | Kind::Other => Err(ComicError::Unsupported),
        })?;
        if entries.is_empty() {
            return Err(ComicError::Empty);
        }
        if kind != Kind::Pdf {
            entries.sort_by(|a, b| natural(&a.1, &b.1));
        }
        Ok(Self {
            kind,
            solid,
            path: path.to_path_buf(),
            entries: entries.into_iter().map(|(i, _)| i).collect(),
            info,
        })
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// One page's image, as stored (PDF pages are drawn, as JPEG).
    pub fn page(&self, page: usize) -> Result<Vec<u8>> {
        let index = *self.entries.get(page).ok_or(ComicError::NoPage(page))?;
        let data = guarded(|| match self.kind {
            Kind::Zip => read_zip(&self.path, index),
            Kind::Rar => read_rar(&self.path, index),
            Kind::Pdf => draw_pdf(&self.path, index),
            Kind::SevenZip | Kind::Other => Err(ComicError::Unsupported),
        })?;
        if image_type(&data).is_none() {
            return Err(ComicError::Broken(format!(
                "page {} isn't an image",
                page + 1
            )));
        }
        Ok(data)
    }

    /// Every page of a solid archive in one pass, handed to `each` with its
    /// number.
    pub fn all_pages(
        &self,
        mut each: impl FnMut(usize, Vec<u8>) -> std::io::Result<()>,
    ) -> Result<()> {
        if self.kind != Kind::Rar {
            for page in 0..self.len() {
                each(page, self.page(page)?)?;
            }
            return Ok(());
        }
        guarded(|| {
            let archive = ArchiveReader::read_path(&self.path).map_err(rar_error)?;
            for item in archive
                .read_members_iter(&self.entries, rar_options())
                .map_err(rar_error)?
            {
                let (index, data) = item.map_err(rar_error)?;
                if let Some(page) = self.entries.iter().position(|e| *e == index) {
                    each(page, data)?;
                }
            }
            Ok(())
        })
    }

    /// The text of `ComicInfo.xml`, if the archive has one.
    pub fn info(&self) -> Option<String> {
        let index = self.info?;
        let data = guarded(|| match self.kind {
            Kind::Zip => read_zip(&self.path, index),
            // In a solid archive this could mean unpacking everything; fine,
            // it is only read while scanning.
            Kind::Rar => read_rar(&self.path, index),
            _ => Err(ComicError::Unsupported),
        })
        .ok()?;
        Some(String::from_utf8_lossy(&data).into_owned())
    }
}

type Listing = (Vec<(usize, String)>, Option<usize>, bool);

fn list_zip(path: &Path) -> Result<Listing> {
    let mut zip = zip::ZipArchive::new(File::open(path)?).map_err(broken)?;
    if zip.len() > MAX_ENTRIES {
        return Err(ComicError::Broken("it has too many files in it".into()));
    }
    let (mut pages, mut info, mut locked) = (Vec::new(), None, false);
    for i in 0..zip.len() {
        let entry = zip.by_index_raw(i).map_err(broken)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().map_err(broken)?.into_owned();
        if is_page(&name) {
            locked |= entry.encrypted();
            pages.push((i, name));
        } else if is_info(&name) {
            info = Some(i);
        }
    }
    if locked {
        return Err(ComicError::Encrypted);
    }
    Ok((pages, info, false))
}

fn read_zip(path: &Path, index: usize) -> Result<Vec<u8>> {
    let mut zip = zip::ZipArchive::new(File::open(path)?).map_err(broken)?;
    let entry = zip.by_index(index).map_err(broken)?;
    let mut data = Vec::with_capacity(entry.size().min(MAX_PAGE_BYTES) as usize);
    // The size in the header can lie, so what is read is capped too.
    entry.take(MAX_PAGE_BYTES + 1).read_to_end(&mut data)?;
    if data.len() as u64 > MAX_PAGE_BYTES {
        return Err(ComicError::Broken("a page in it is too large".into()));
    }
    Ok(data)
}

fn rar_options() -> ArchiveReadOptions<'static> {
    let mut options = ArchiveReadOptions::default();
    options.max_header_count = Some(MAX_ENTRIES as u64);
    options.max_member_output_bytes = Some(MAX_PAGE_BYTES);
    options.max_total_output_bytes = Some(MAX_TOTAL_BYTES);
    options
}

fn list_rar(path: &Path) -> Result<Listing> {
    let archive = ArchiveReader::read_path_with_options(path, rar_options()).map_err(rar_error)?;
    let (mut pages, mut info, mut locked, mut solid) = (Vec::new(), None, false, false);
    for (i, member) in archive.members().enumerate() {
        if member.meta.is_directory || !member.meta.has_payload() {
            continue;
        }
        solid |= member.is_solid();
        let name = member
            .decoded_name(None)
            .map(|n| String::from_utf8_lossy(&n).into_owned())
            .unwrap_or_else(|_| member.meta.name_lossy());
        if is_page(&name) {
            locked |= member.meta.is_encrypted;
            pages.push((i, name));
        } else if is_info(&name) {
            info = Some(i);
        }
    }
    if locked {
        return Err(ComicError::Encrypted);
    }
    Ok((pages, info, solid))
}

fn read_rar(path: &Path, index: usize) -> Result<Vec<u8>> {
    ArchiveReader::read_path_with_options(path, rar_options())
        .map_err(rar_error)?
        .read_member_at_with_options(index, rar_options())
        .map_err(rar_error)?
        .ok_or_else(|| ComicError::Broken("a page in it is empty".into()))
}

fn load_pdf(path: &Path) -> Result<hayro::hayro_syntax::Pdf> {
    if path.metadata()?.len() > MAX_PDF_BYTES {
        return Err(ComicError::Broken("the PDF is too large".into()));
    }
    hayro::hayro_syntax::Pdf::new(std::fs::read(path)?)
        .map_err(|e| ComicError::Broken(format!("the PDF can't be read ({e:?})")))
}

fn list_pdf(path: &Path) -> Result<Listing> {
    let count = load_pdf(path)?.pages().len().min(MAX_ENTRIES);
    Ok((
        (0..count).map(|i| (i, String::new())).collect(),
        None,
        false,
    ))
}

fn draw_pdf(path: &Path, index: usize) -> Result<Vec<u8>> {
    use hayro::vello_cpu::color::palette::css::WHITE;
    use hayro::{PixmapSettings, RenderCache, RenderSettings, render};

    let pdf = load_pdf(path)?;
    let page = pdf.pages().get(index).ok_or(ComicError::NoPage(index))?;
    let (width, height) = page.render_dimensions();
    let long = width.max(height);
    if !(1.0..=100_000.0).contains(&long) || width.min(height) < 1.0 {
        return Err(ComicError::Broken("a page in it has no size".into()));
    }
    let scale = PDF_SIDE / long;
    let pixmap = render(
        page,
        &RenderCache::new(),
        &hayro::hayro_interpret::InterpreterSettings::default(),
        &RenderSettings::default(),
        &PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: WHITE,
        },
    );
    let (w, h) = (u32::from(pixmap.width()), u32::from(pixmap.height()));
    // Drawn on white, so the alpha channel has nothing left to say.
    let rgb: Vec<u8> = pixmap
        .data_as_u8_slice()
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    let image = image::RgbImage::from_raw(w, h, rgb)
        .ok_or_else(|| ComicError::Broken("a page in it could not be drawn".into()))?;
    encode_jpeg(&image, 90).map_err(broken)
}

pub fn encode_jpeg(image: &image::RgbImage, quality: u8) -> image::ImageResult<Vec<u8>> {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality).encode_image(image)?;
    Ok(out)
}

/// Decode an image, refusing absurd sizes.
pub fn decode(data: &[u8]) -> Result<image::DynamicImage> {
    guarded(|| {
        let mut reader = image::ImageReader::new(Cursor::new(data))
            .with_guessed_format()
            .map_err(broken)?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(MAX_SIDE);
        limits.max_image_height = Some(MAX_SIDE);
        limits.max_alloc = Some(1024 * 1024 * 1024);
        reader.limits(limits);
        reader.decode().map_err(broken)
    })
}

/// An image's width and height, without decoding it.
pub fn dimensions(data: &[u8]) -> Option<(u32, u32)> {
    image::ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()
}

/// Whether an archive's name list is that of a comic: pages, and hardly
/// anything else. Tells a comic that was posted as `.zip` or `.rar`, or lost
/// its extension, from an archive holding comics.
pub fn holds_pages(path: &Path) -> bool {
    Comic::open(path).is_ok_and(|c| c.kind != Kind::Pdf && c.len() >= 3)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    /// A page with its number drawn as `n` dark panels.
    pub fn page(n: usize) -> Vec<u8> {
        let mut image = image::RgbImage::from_pixel(200, 300, image::Rgb([255, 255, 255]));
        for (x, y, p) in image.enumerate_pixels_mut() {
            if (10..190).contains(&x) && (10 + n as u32 * 10..290).contains(&y) {
                *p = image::Rgb([(x % 256) as u8, (y % 256) as u8, n as u8 * 9]);
            }
        }
        encode_jpeg(&image, 85).unwrap()
    }

    pub fn write_cbz(path: &Path, pages: usize, info: Option<&str>) {
        let mut zip = zip::ZipWriter::new(File::create(path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        // Out of order on purpose
        for n in (0..pages).rev() {
            zip.start_file(format!("art/Page {}.jpg", n + 1), options)
                .unwrap();
            zip.write_all(&page(n)).unwrap();
        }
        zip.start_file("__MACOSX/art/Page 1.jpg", options).unwrap();
        zip.write_all(b"junk").unwrap();
        if let Some(info) = info {
            zip.start_file("ComicInfo.xml", options).unwrap();
            zip.write_all(info.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    fn rar(version: rars::ArchiveVersion, solid: bool) -> rars::builder::Builder {
        let mut b = rars::builder::Builder::new(version).solid(solid);
        for n in [2, 0, 1] {
            b.add_bytes(
                format!("p{:02}.jpg", n + 1).into_bytes(),
                page(n),
                None,
                None,
            )
            .unwrap();
        }
        b
    }

    pub struct Temp(pub PathBuf);
    impl Temp {
        pub fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("trixtr-comic-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn names_sort_as_people_expect() {
        let mut names = vec!["p10.jpg", "P2.jpg", "p1.jpg", "p02b.jpg"];
        names.sort_by(|a, b| natural(a, b));
        assert_eq!(names, ["p1.jpg", "P2.jpg", "p02b.jpg", "p10.jpg"]);
    }

    #[test]
    fn reads_zip_whatever_its_extension() {
        let t = Temp::new();
        // Many .cbr files are really ZIPs
        let path = t.0.join("x.cbr");
        write_cbz(&path, 12, Some("<ComicInfo/>"));
        let comic = Comic::open(&path).unwrap();
        assert_eq!((comic.kind, comic.len()), (Kind::Zip, 12));
        for n in [0, 1, 11] {
            assert_eq!(comic.page(n).unwrap(), page(n), "page {n}");
        }
        assert_eq!(comic.info().as_deref(), Some("<ComicInfo/>"));
        assert!(matches!(comic.page(12), Err(ComicError::NoPage(12))));
        assert!(holds_pages(&path));
    }

    #[test]
    fn reads_every_rar_generation_solid_or_not() {
        let t = Temp::new();
        for version in [
            rars::ArchiveVersion::Rar20,
            rars::ArchiveVersion::Rar29,
            rars::ArchiveVersion::Rar40,
            rars::ArchiveVersion::Rar50,
        ] {
            for solid in [false, true] {
                let path = t.0.join(format!("{version:?}-{solid}.cbr"));
                std::fs::write(&path, rar(version, solid).to_bytes().unwrap()).unwrap();
                let comic = Comic::open(&path).unwrap();
                assert_eq!((comic.kind, comic.len()), (Kind::Rar, 3), "{version:?}");
                assert_eq!(comic.solid, solid, "{version:?}");
                for n in 0..3 {
                    assert_eq!(comic.page(n).unwrap(), page(n), "{version:?} {solid} {n}");
                }
                let mut seen = [false; 3];
                comic
                    .all_pages(|n, data| {
                        assert_eq!(data, page(n));
                        seen[n] = true;
                        Ok(())
                    })
                    .unwrap();
                assert_eq!(seen, [true; 3]);
            }
        }
    }

    /// The smallest PDF with `pages` pages, each a JPEG filling it.
    pub fn write_pdf(path: &Path, pages: usize) {
        let (mut out, mut offsets) = (b"%PDF-1.4\n".to_vec(), Vec::new());
        let mut object = |out: &mut Vec<u8>, body: &[u8]| {
            offsets.push(out.len());
            out.extend(format!("{} 0 obj\n", offsets.len()).bytes());
            out.extend(body);
            out.extend(b"\nendobj\n");
        };
        object(&mut out, b"<</Type/Catalog/Pages 2 0 R>>");
        let kids: String = (0..pages).map(|n| format!("{} 0 R ", 3 + n * 3)).collect();
        object(
            &mut out,
            format!("<</Type/Pages/Kids[{kids}]/Count {pages}>>").as_bytes(),
        );
        for n in 0..pages {
            let id = 3 + n * 3;
            object(&mut out, format!(
                "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 300]/Contents {} 0 R/Resources<</XObject<</I {} 0 R>>>>>>",
                id + 1, id + 2).as_bytes());
            let draw = "q 200 0 0 300 0 0 cm /I Do Q";
            object(
                &mut out,
                format!("<</Length {}>>stream\n{draw}\nendstream", draw.len()).as_bytes(),
            );
            let jpeg = page(n);
            let mut image = format!("<</Type/XObject/Subtype/Image/Width 200/Height 300/ColorSpace/DeviceRGB/BitsPerComponent 8/Filter/DCTDecode/Length {}>>stream\n", jpeg.len()).into_bytes();
            image.extend(jpeg);
            image.extend(b"\nendstream");
            object(&mut out, &image);
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).bytes());
        for o in &offsets {
            out.extend(format!("{o:010} 00000 n \n").bytes());
        }
        out.extend(
            format!(
                "trailer<</Size {}/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF",
                offsets.len() + 1
            )
            .bytes(),
        );
        std::fs::write(path, out).unwrap();
    }

    #[test]
    fn draws_pdf_pages() {
        let t = Temp::new();
        let path = t.0.join("x.pdf");
        write_pdf(&path, 2);
        let comic = Comic::open(&path).unwrap();
        assert_eq!((comic.kind, comic.len()), (Kind::Pdf, 2));
        let drawn = decode(&comic.page(1).unwrap()).unwrap().to_rgb8();
        let original = decode(&page(1)).unwrap().to_rgb8();
        assert!(drawn.height() >= 2590, "{}", drawn.height());
        let scale = drawn.height() as f32 / 300.0;
        for (x, y) in [(5, 5), (100, 150), (150, 250)] {
            let a = drawn.get_pixel((x as f32 * scale) as u32, (y as f32 * scale) as u32);
            let b = original.get_pixel(x, y);
            let apart = (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap();
            assert!(apart < 25, "at {x},{y}: {a:?} and {b:?}");
        }
    }

    #[test]
    fn broken_files_are_errors() {
        let t = Temp::new();
        let good = rar(rars::ArchiveVersion::Rar50, false).to_bytes().unwrap();
        for (name, data) in [
            ("empty.cbz", Vec::new()),
            ("text.cbz", b"hello there, this is not a comic".to_vec()),
            ("cut.cbr", good[..good.len() / 2].to_vec()),
            ("zip.cbz", b"PK\x03\x04garbage garbage garbage".to_vec()),
            ("pdf.pdf", b"%PDF-1.7 nothing else".to_vec()),
        ] {
            let path = t.0.join(name);
            std::fs::write(&path, data).unwrap();
            let all = Comic::open(&path)
                .and_then(|c| (0..c.len()).map(|n| c.page(n)).collect::<Result<Vec<_>>>());
            assert!(all.is_err(), "{name}");
        }
        let locked = rar(rars::ArchiveVersion::Rar50, false)
            .password(Some(b"secret".to_vec()))
            .to_bytes()
            .unwrap();
        let path = t.0.join("locked.cbr");
        std::fs::write(&path, locked).unwrap();
        assert!(matches!(Comic::open(&path), Err(ComicError::Encrypted)));
    }
}
