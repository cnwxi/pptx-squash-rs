use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use pptx_squash::{Report, squash};
use tempfile::TempDir;
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

const RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const P14: &str = "http://schemas.microsoft.com/office/powerpoint/2010/main";
const MEDIA: &str = "http://schemas.microsoft.com/office/2007/relationships/media";
const MANIFEST: &str = "[Content_Types].xml";
const SLIDE: &str = "ppt/slides/slide1.xml";
const SLIDE_RELS: &str = "ppt/slides/_rels/slide1.xml.rels";

struct Fixture {
    dir: TempDir,
    input: PathBuf,
    output: PathBuf,
}

impl Fixture {
    fn new(parts: &[(&str, &[u8])], extra_types: &str, extra_root_rels: &str) -> Self {
        Self::with_presentation(parts, extra_types, extra_root_rels, b"<presentation/>")
    }

    fn with_presentation(
        parts: &[(&str, &[u8])],
        extra_types: &str,
        extra_root_rels: &str,
        presentation: &[u8],
    ) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("input.pptx");
        let output = dir.path().join("output.pptx");
        let manifest = format!(
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
            <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
            <Default Extension="xml" ContentType="application/xml"/>
            <Default Extension="png" ContentType="image/png"/>
            <Override PartName="/ppt/presentation.xml"
             ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/>
            {extra_types}</Types>"#
        );
        let rels = relationships(&format!(
            r#"
            <Relationship Id="presentation" Type="{R}/officeDocument" Target="ppt/presentation.xml"/>
            {extra_root_rels}"#
        ));
        let mut zip = ZipWriter::new(File::create(&input).unwrap());
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for &(name, bytes) in [
            (MANIFEST, manifest.as_bytes()),
            ("_rels/.rels", rels.as_bytes()),
            ("ppt/presentation.xml", presentation),
        ]
        .iter()
        .chain(parts)
        {
            zip.start_file(name, options).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
        Self { dir, input, output }
    }

    fn run(&self) -> Report {
        squash(&self.input, &self.output).unwrap()
    }
}

fn relationships(contents: &str) -> String {
    format!(r#"<Relationships xmlns="{RELS}">{contents}</Relationships>"#)
}

fn slide(contents: &str) -> String {
    format!(
        r#"<p:sld xmlns:p="{P}" xmlns:a="{A}" xmlns:rel="{R}" xmlns:m="{P14}">{contents}</p:sld>"#
    )
}

fn names(path: &Path) -> Vec<String> {
    ZipArchive::new(File::open(path).unwrap())
        .unwrap()
        .file_names()
        .map(|name| name.unwrap().into_owned())
        .collect()
}

fn read_part(path: &Path, name: &str) -> Vec<u8> {
    let mut zip = ZipArchive::new(File::open(path).unwrap()).unwrap();
    let mut data = Vec::new();
    zip.by_name(name).unwrap().read_to_end(&mut data).unwrap();
    data
}

fn read_text(path: &Path, name: &str) -> String {
    String::from_utf8(read_part(path, name)).unwrap()
}

#[test]
fn embedded_video_and_audio_keep_posters_actions_and_unrelated_timing() {
    let slide_xml = slide(
        r#"<p:cSld><p:spTree><p:pic>
        <p:nvPicPr>
          <p:cNvPr id="4" name="Movie"><a:hlinkClick rel:id="" action="ppaction://media"/></p:cNvPr>
          <p:cNvPicPr/>
          <p:nvPr><a:videoFile rel:link="legacyVideo"/><p:extLst>
            <p:ext uri="media"><m:media rel:embed="video"/></p:ext>
            <p:ext uri="other"><m:custom/></p:ext>
          </p:extLst></p:nvPr>
        </p:nvPicPr>
        <p:blipFill><a:blip rel:embed="poster"/></p:blipFill>
    </p:pic><p:pic>
        <p:nvPicPr><p:cNvPr id="5" name="Audio"/><p:cNvPicPr/>
        <p:nvPr><a:audioFile rel:link="audio"/></p:nvPr></p:nvPicPr>
        <p:blipFill><a:blip rel:embed="poster"/></p:blipFill>
    </p:pic><p:sp><p:txBody><a:p><a:r><a:t>文字 &amp; text</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld>
    <p:transition><p:sndAc><p:stSnd><p:snd rel:embed="audio"/></p:stSnd></p:sndAc></p:transition>
    <p:timing><p:tnLst>
      <p:video><p:cMediaNode><p:tgtEl><p:spTgt spid="4"/></p:tgtEl></p:cMediaNode></p:video>
      <p:audio><p:cMediaNode><p:tgtEl><p:sndTgt rel:embed="audio"/></p:tgtEl></p:cMediaNode></p:audio>
      <p:anim><p:cBhvr><p:tgtEl><p:spTgt spid="4"/></p:tgtEl></p:cBhvr></p:anim>
    </p:tnLst></p:timing>"#,
    );
    let rels = relationships(&format!(
        r#"
      <Relationship Id="legacyVideo" Type="{R}/video" Target="../media/movie%20clip.mp4"/>
      <Relationship Id="video" Type="{MEDIA}" Target="/PPT/media/Movie%20Clip.mp4"/>
      <Relationship Id="audio" Type="{R}/audio" Target="../media/clip.wav"/>
      <Relationship Id="poster" Type="{R}/image" Target="../media/poster.png"/>"#
    ));
    let fixture = Fixture::new(
        &[
            (SLIDE, slide_xml.as_bytes()),
            (SLIDE_RELS, rels.as_bytes()),
            ("ppt/media/Movie Clip.mp4", b"movie"),
            ("ppt/media/clip.wav", b"sound"),
            ("ppt/media/poster.png", b"poster"),
        ],
        r#"<Default Extension="wav" ContentType="audio/wav"/>
          <Override PartName="/ppt/media/Movie%20Clip.mp4" ContentType="video/mp4"/>"#,
        "",
    );
    let report = fixture.run();
    assert_eq!(report.removed_parts, 2);
    assert!(report.output_bytes < report.input_bytes);
    assert!(
        !names(&fixture.output)
            .iter()
            .any(|n| n.ends_with(".mp4") || n.ends_with(".wav"))
    );
    assert_eq!(
        read_part(&fixture.output, "ppt/media/poster.png"),
        b"poster"
    );
    let xml = read_text(&fixture.output, SLIDE);
    let doc = roxmltree::Document::parse(&xml).unwrap();
    for (ns, tag) in [
        (A, "videoFile"),
        (A, "audioFile"),
        (P, "video"),
        (P, "audio"),
        (P, "sndAc"),
        (A, "hlinkClick"),
        (P14, "media"),
    ] {
        assert!(
            !doc.descendants().any(|n| n.has_tag_name((ns, tag))),
            "{tag}"
        );
    }
    assert_eq!(
        doc.descendants()
            .filter(|n| n.has_tag_name((P, "pic")))
            .count(),
        2
    );
    assert!(xml.contains("<a:t>文字 &amp; text</a:t>"));
    assert!(xml.contains(r#"<a:blip rel:embed="poster"/>"#));
    assert!(xml.contains("<p:anim>"));
    assert!(xml.contains("<m:custom/>"));
    assert!(!read_text(&fixture.output, MANIFEST).contains("Movie%20Clip"));
    let rels = read_text(&fixture.output, SLIDE_RELS);
    assert!(rels.contains(r#"Id="poster""#));
    assert!(!rels.contains("legacyVideo"));
    assert!(!rels.contains(r#"Id="audio""#));
}

#[test]
fn keeps_media_part_with_a_surviving_reference() {
    let slide_xml = slide(r#"<p:nvPr><a:videoFile rel:link="play"/></p:nvPr>"#);
    let rels = relationships(&format!(
        r#"<Relationship Id="play" Type="{R}/video" Target="../media/clip.mp4"/>
        <Relationship Id="open" Type="{R}/hyperlink" Target="../media/clip.mp4"/>"#
    ));
    let fixture = Fixture::new(
        &[
            (SLIDE, slide_xml.as_bytes()),
            (SLIDE_RELS, rels.as_bytes()),
            ("ppt/media/clip.mp4", b"shared media"),
        ],
        "",
        "",
    );
    assert_eq!(fixture.run().removed_parts, 0);
    assert_eq!(
        read_part(&fixture.output, "ppt/media/clip.mp4"),
        b"shared media"
    );
    let xml = read_text(&fixture.output, SLIDE_RELS);
    assert!(!xml.contains(r#"Id="play""#));
    assert!(xml.contains(r#"Id="open""#));
}

#[test]
fn removes_orphaned_media_but_keeps_external_links_byte_for_byte() {
    let slide_xml = slide(r#"<a:videoFile rel:link="external"/>"#);
    let rels = relationships(&format!(
        r#"<Relationship Id="external" Type="{R}/video"
        TargetMode="External" Target="https://example.invalid/m.mp4"/>"#
    ));
    let parts = [(SLIDE, slide_xml.as_bytes()), (SLIDE_RELS, rels.as_bytes())];
    let fixture = Fixture::new(&parts, "", "");
    let report = fixture.run();
    assert_eq!(report.removed_parts, 0);
    assert_eq!(
        fs::read(&fixture.input).unwrap(),
        fs::read(&fixture.output).unwrap()
    );

    let fixture = Fixture::new(
        &[parts[0], parts[1], ("ppt/media/orphan.mp4", b"orphan")],
        r#"<Default Extension="mp4" ContentType="video/mp4"/>"#,
        "",
    );
    assert_eq!(fixture.run().removed_parts, 1);
    assert_eq!(read_text(&fixture.output, SLIDE_RELS), rels);
    assert_eq!(read_text(&fixture.output, SLIDE), slide_xml);
}

#[test]
fn handles_strict_namespaces_and_preserves_utf16() {
    let strict_p = "http://purl.oclc.org/ooxml/presentationml/main";
    let strict_a = "http://purl.oclc.org/ooxml/drawingml/main";
    let strict_r = "http://purl.oclc.org/ooxml/officeDocument/relationships";
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?><x:sld xmlns:x="{strict_p}" xmlns:y="{strict_a}" xmlns:z="{strict_r}">
        <x:nvPr><y:videoFile z:link="vid"/></x:nvPr><y:t>测试</y:t></x:sld>"#
    );
    let encoded: Vec<_> = std::iter::once(0xFEFF)
        .chain(xml.encode_utf16())
        .flat_map(u16::to_be_bytes)
        .collect();
    let rels = relationships(&format!(
        r#"<Relationship Id="vid" Type="{strict_r}/video" Target="../media/m.mp4"/>"#
    ));
    let fixture = Fixture::new(
        &[
            (SLIDE, &encoded),
            (SLIDE_RELS, rels.as_bytes()),
            ("ppt/media/m.mp4", b"movie"),
        ],
        "",
        "",
    );
    assert_eq!(fixture.run().removed_parts, 1);
    let output = read_part(&fixture.output, SLIDE);
    assert!(output.starts_with(&[0xFE, 0xFF]));
    let (units, remainder) = output[2..].as_chunks::<2>();
    assert!(remainder.is_empty());
    let utf16: Vec<_> = units.iter().copied().map(u16::from_be_bytes).collect();
    let decoded = String::from_utf16(&utf16).unwrap();
    roxmltree::Document::parse(&decoded).unwrap();
    assert!(decoded.contains("测试"));
    assert!(!decoded.contains("videoFile"));
}

#[test]
fn unsupported_media_markup_leaves_no_output() {
    let slide_xml = slide(r#"<p:unknown rel:id="vid"/>"#);
    let rels = relationships(&format!(
        r#"<Relationship Id="vid" Type="{R}/video" Target="../media/m.mp4"/>"#
    ));
    let fixture = Fixture::new(
        &[
            (SLIDE, slide_xml.as_bytes()),
            (SLIDE_RELS, rels.as_bytes()),
            ("ppt/media/m.mp4", b"movie"),
        ],
        "",
        "",
    );
    let error = squash(&fixture.input, &fixture.output).unwrap_err();
    assert!(error.to_string().contains("unsupported media reference"));
    assert!(!fixture.output.exists());
}

#[test]
fn never_overwrites_output_and_cli_supplies_default_path() {
    let fixture = Fixture::new(&[], "", "");
    assert!(squash(&fixture.input, &fixture.input).is_err());
    fs::write(&fixture.output, b"keep").unwrap();
    assert!(squash(&fixture.input, &fixture.output).is_err());
    assert_eq!(fs::read(&fixture.output).unwrap(), b"keep");
    let run = Command::new(env!("CARGO_BIN_EXE_pptx-squash"))
        .current_dir(fixture.dir.path())
        .arg("input.pptx")
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(fixture.dir.path().join("input.squashed.pptx").is_file());
}

#[test]
fn refuses_to_edit_a_signed_package() {
    let fixture = Fixture::new(
        &[("ppt/media/orphan.mp4", b"orphan")],
        r#"<Default Extension="mp4" ContentType="video/mp4"/>"#,
        r#"<Relationship Id="signature" Type="http://schemas.openxmlformats.org/package/2006/relationships/digital-signature/origin"
              Target="_xmlsignatures/origin.sigs"/>"#,
    );
    let error = squash(&fixture.input, &fixture.output).unwrap_err();
    assert!(error.to_string().contains("digitally signed"));
    assert!(!fixture.output.exists());
}

// Locally generated 64x48 H.264 clip with two frames (red then blue).
#[test]
fn missing_and_empty_fills_share_one_first_frame() {
    if !cfg!(target_os = "macos") && Command::new("ffmpeg").arg("-version").output().is_err() {
        eprintln!("skipping decoder integration test: ffmpeg unavailable");
        return;
    }
    let xml = slide(
        r#"<p:pic><p:nvPicPr><p:cNvPr id="8"/><p:nvPr><a:videoFile rel:link="vid"/></p:nvPr></p:nvPicPr><p:spPr/></p:pic>
        <p:pic><p:nvPicPr><p:cNvPr id="9"/><p:nvPr><m:media rel:embed="vid"/></p:nvPr></p:nvPicPr><p:blipFill><a:blip/></p:blipFill><p:spPr/></p:pic>"#,
    );
    let rels = relationships(&format!(
        r#"<Relationship Id="vid" Type="{R}/video" Target="../media/v.mp4"/>
        <Relationship Id="rIdPoster1" Type="{R}/image" Target="../media/poster1.jpg"/>"#
    ));
    let fixture = Fixture::new(
        &[
            (SLIDE, xml.as_bytes()),
            (SLIDE_RELS, rels.as_bytes()),
            ("ppt/media/v.mp4", include_bytes!("data/red-blue.mp4")),
            ("ppt/media/poster1.jpg", b"existing"),
        ],
        "",
        "",
    );
    assert_eq!(fixture.run().removed_parts, 1);
    let xml = read_text(&fixture.output, SLIDE);
    let doc = roxmltree::Document::parse(&xml).unwrap();
    let rels = read_text(&fixture.output, SLIDE_RELS);
    let relationships = roxmltree::Document::parse(&rels).unwrap();
    let blips: Vec<_> = doc
        .descendants()
        .filter(|n| n.has_tag_name((A, "blip")))
        .collect();
    assert_eq!(blips.len(), 2);
    for blip in blips {
        let id = blip.attribute((R, "embed")).unwrap();
        assert_ne!(id, "rIdPoster1");
        assert!(
            relationships
                .descendants()
                .any(|n| n.attribute("Id") == Some(id)
                    && n.attribute("Target") == Some("/ppt/media/poster2.jpg"))
        );
    }
    assert!(
        read_text(&fixture.output, MANIFEST)
            .contains(r#"PartName="/ppt/media/poster2.jpg" ContentType="image/jpeg""#)
    );
    assert!(read_part(&fixture.output, "ppt/media/poster2.jpg").starts_with(&[0xff, 0xd8]));
    assert_eq!(
        read_part(&fixture.output, "ppt/media/poster1.jpg"),
        b"existing"
    );
}

#[test]
fn undecodable_video_without_poster_fails_without_output() {
    let xml = slide(
        r#"<p:pic><p:nvPicPr><p:nvPr><a:videoFile rel:link="vid"/></p:nvPr></p:nvPicPr></p:pic>"#,
    );
    let rels = relationships(&format!(
        r#"<Relationship Id="vid" Type="{R}/video" Target="../media/v.mp4"/>"#
    ));
    let fixture = Fixture::new(
        &[
            (SLIDE, xml.as_bytes()),
            (SLIDE_RELS, rels.as_bytes()),
            ("ppt/media/v.mp4", b"invalid"),
        ],
        "",
        "",
    );
    assert!(
        squash(&fixture.input, &fixture.output)
            .unwrap_err()
            .to_string()
            .contains("v.mp4")
    );
    assert!(!fixture.output.exists());
}

#[test]
fn font_removal_preserves_text_styles_and_unrelated_relationships() {
    let pres = format!(
        r#"<p:presentation xmlns:p="{P}" xmlns:r="{R}" embedTrueTypeFonts="1" saveSubsetFonts="1">
        <p:embeddedFontLst><p:embeddedFont><p:font typeface="Sample"/><p:regular r:id="f1"/><p:bold r:id="f2"/></p:embeddedFont></p:embeddedFontLst>
        <p:defaultTextStyle><p:latin typeface="Sample"/></p:defaultTextStyle></p:presentation>"#
    );
    let rels = relationships(&format!(
        r#"<Relationship Id="f1" Type="{R}/font" Target="fonts/1.fntdata"/>
        <Relationship Id="f2" Type="{R}/font" Target="fonts/2.fntdata"/>
        <Relationship Id="slide" Type="{R}/slide" Target="slides/slide1.xml"/>"#
    ));
    let rel_path = "ppt/_rels/presentation.xml.rels";
    let fixture = Fixture::with_presentation(
        &[
            (rel_path, rels.as_bytes()),
            (SLIDE, b"<slide/>"),
            ("ppt/fonts/1.fntdata", b"regular"),
            ("ppt/fonts/2.fntdata", b"bold"),
            ("ppt/fonts/3.fntdata", b"orphan"),
        ],
        r#"<Default Extension="fntdata" ContentType="application/x-fontdata"/><Override PartName="/ppt/fonts/1.fntdata" ContentType="application/x-fontdata"/>"#,
        "",
        pres.as_bytes(),
    );
    let report = fixture.run();
    assert_eq!(report.removed_fonts, 3);
    assert_eq!(report.removed_parts, 0);
    assert!(!names(&fixture.output).iter().any(|p| p.contains("fonts/")));
    let main = read_text(&fixture.output, "ppt/presentation.xml");
    assert!(!main.contains("embeddedFont"));
    assert!(!main.contains("embedTrueTypeFonts"));
    assert!(!main.contains("saveSubsetFonts"));
    assert!(main.contains(r#"typeface="Sample""#));
    assert!(!read_text(&fixture.output, MANIFEST).contains("fntdata"));
    assert!(read_text(&fixture.output, rel_path).contains("slide1.xml"));
    assert!(!read_text(&fixture.output, rel_path).contains("fonts/"));
    let keep = fixture.dir.path().join("keep.pptx");
    let output = Command::new(env!("CARGO_BIN_EXE_pptx-squash"))
        .arg("--keep-fonts")
        .arg(&fixture.input)
        .arg(&keep)
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(fs::read(keep).unwrap(), fs::read(fixture.input).unwrap());
}

fn raster(transparent: bool) -> Vec<u8> {
    let mut seed = 23u32;
    let bitmap = image::RgbaImage::from_fn(3200, 64, |_, _| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let [r, g, b, _] = seed.to_be_bytes();
        image::Rgba([r, g, b, if transparent { 128 } else { 255 }])
    });
    let mut out = std::io::Cursor::new(Vec::new());
    bitmap.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

#[test]
fn opaque_png_becomes_jpeg_across_slides_and_alpha_stays_png() {
    let photo = raster(false);
    let alpha = raster(true);
    let rels = relationships(&format!(
        r#"<Relationship Id="photo" Type="{R}/image" Target="../media/photo.png"/>
       <Relationship Id="alpha" Type="{R}/image" Target="../media/alpha.png"/>
       <Relationship Id="web" Type="{R}/image" TargetMode="External" Target="https://example.invalid/external.png"/>"#
    ));
    let rel2 = "ppt/slides/_rels/slide2.xml.rels";
    let fixture = Fixture::new(
        &[
            (SLIDE, b"<slide/>"),
            (SLIDE_RELS, rels.as_bytes()),
            ("ppt/slides/slide2.xml", b"<slide/>"),
            (rel2, rels.as_bytes()),
            ("ppt/media/photo.png", &photo),
            ("ppt/media/alpha.png", &alpha),
        ],
        r#"<Override PartName="/ppt/media/photo.png" ContentType="image/png"/>"#,
        "",
    );
    let report = fixture.run();
    assert_eq!(report.compressed_images, 2);
    assert!(report.output_bytes < report.input_bytes / 2);
    for rel in [SLIDE_RELS, rel2] {
        let xml = read_text(&fixture.output, rel);
        assert!(xml.contains(r#"Target="/ppt/media/squashed1.jpg""#));
        assert!(xml.contains("external.png"));
    }
    let manifest = read_text(&fixture.output, MANIFEST);
    assert!(manifest.contains("image/jpeg"));
    assert!(!manifest.contains("photo.png"));
    let rgb = read_part(&fixture.output, "ppt/media/squashed1.jpg");
    assert_eq!(image::guess_format(&rgb).unwrap(), image::ImageFormat::Jpeg);
    let photo = image::load_from_memory(&rgb).unwrap();
    assert_eq!((photo.width(), photo.height()), (1600, 32));
    let alpha = image::load_from_memory(&read_part(&fixture.output, "ppt/media/alpha.png"))
        .unwrap()
        .to_rgba8();
    assert_eq!(alpha.dimensions(), (1600, 32));
    assert_eq!(alpha.get_pixel(0, 0)[3], 128);
    let keep = fixture.dir.path().join("original.pptx");
    let output = Command::new(env!("CARGO_BIN_EXE_pptx-squash"))
        .arg("--keep-images")
        .arg(&fixture.input)
        .arg(&keep)
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(fs::read(keep).unwrap(), fs::read(&fixture.input).unwrap());
}
