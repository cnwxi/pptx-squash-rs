//! Reduce PowerPoint file size by removing media and fonts and optimizing pictures.

mod frame;
mod pictures;
use roxmltree::{Document, Node, NodeId};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::Path;
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

const CONTENT_TYPES: &str = "[Content_Types].xml";
const CT_NS: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const OFFICE_REL: [&str; 2] = [
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    "http://purl.oclc.org/ooxml/officeDocument/relationships",
];
const OFFICE_MEDIA_REL: &str = "http://schemas.microsoft.com/office/2007/relationships/media";
const P_NS: [&str; 2] = [
    "http://schemas.openxmlformats.org/presentationml/2006/main",
    "http://purl.oclc.org/ooxml/presentationml/main",
];
const A_NS: [&str; 2] = [
    "http://schemas.openxmlformats.org/drawingml/2006/main",
    "http://purl.oclc.org/ooxml/drawingml/main",
];
const P14_NS: &str = "http://schemas.microsoft.com/office/powerpoint/2010/main";
const PPTX_MIME: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml";
const MAX_XML_BYTES: u64 = 32 * 1024 * 1024;

/// Sizes are in bytes. A shared media file is counted only when it is deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    pub removed_parts: usize,
    pub removed_fonts: usize,
    pub compressed_images: usize,
    pub input_bytes: u64,
    pub output_bytes: u64,
}

/// Optional, irreversible optimizations applied in addition to media removal.
#[derive(Debug, Clone, Copy)]
pub struct Options {
    pub compress_images: bool,
    pub remove_fonts: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            compress_images: true,
            remove_fonts: true,
        }
    }
}

/// Write a new presentation. Existing output files are never replaced.
/// The output becomes visible at its final path only once writing succeeds.
pub fn squash(input: impl AsRef<Path>, output: impl AsRef<Path>) -> Result<Report> {
    squash_with_options(input, output, Options::default())
}

pub fn squash_with_options(
    input: impl AsRef<Path>,
    output: impl AsRef<Path>,
    options: Options,
) -> Result<Report> {
    let output = output.as_ref();
    if output.symlink_metadata().is_ok() {
        return Err("output already exists".into());
    }
    let source = File::open(input)?;
    let input_bytes = source.metadata()?.len();
    let mut archive = ZipArchive::new(BufReader::new(source))?;
    let files = index_parts(&mut archive)?;
    let mut plan = plan(&mut archive, &files, options)?;
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;

    if plan.remove.is_empty() && plan.rewrite.is_empty() && plan.compressed.is_empty() {
        let mut source = archive.into_inner();
        source.seek(SeekFrom::Start(0))?;
        std::io::copy(&mut source, temporary.as_file_mut())?;
    } else {
        let mut writer = ZipWriter::new(BufWriter::new(temporary.as_file_mut()));
        for i in 0..archive.len() {
            let part = archive.by_index_raw(i)?;
            let name = part.name()?;
            let key = archive_key(&name)?;
            if plan.remove.contains(&key) {
                continue;
            }
            if let Some((new_name, range)) = plan.compressed.get(&key) {
                writer.start_file(
                    new_name.as_deref().unwrap_or(&name),
                    SimpleFileOptions::default()
                        .compression_method(CompressionMethod::Deflated)
                        .compression_level(Some(9)),
                )?;
                let data = plan.image_store.as_mut().ok_or("missing image data")?;
                data.seek(SeekFrom::Start(range.start))?;
                let length = range.end - range.start;
                if std::io::copy(&mut data.take(length), &mut writer)? != length {
                    return Err("truncated temporary image data".into());
                }
            } else if let Some(xml) = plan.rewrite.get(&key) {
                let options = SimpleFileOptions::default()
                    .compression_method(CompressionMethod::Deflated)
                    .compression_level(Some(9))
                    .last_modified_time(part.last_modified().unwrap_or_default());
                writer.start_file(name, options)?;
                writer.write_all(xml)?;
            } else {
                writer.raw_copy_file(part)?;
            }
        }
        for (path, jpeg) in plan.posters.values() {
            writer.start_file(
                path,
                SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
            )?;
            writer.write_all(jpeg)?;
        }
        writer.finish()?.flush()?;
    }
    let output_bytes = temporary.as_file().metadata()?.len();
    temporary.persist_noclobber(output).map_err(|e| e.error)?;

    Ok(Report {
        removed_parts: plan.removed_media,
        removed_fonts: plan.removed_fonts,
        compressed_images: plan.compressed.len(),
        input_bytes,
        output_bytes,
    })
}

fn index_parts<R: Read + Seek>(archive: &mut ZipArchive<R>) -> Result<HashMap<String, usize>> {
    let mut files = HashMap::new();
    for i in 0..archive.len() {
        let part = archive.by_index_raw(i)?;
        let name = part.name()?;
        if part.encrypted() {
            return Err("encrypted ZIP entries are unsupported".into());
        }
        if !matches!(
            part.compression(),
            CompressionMethod::Stored | CompressionMethod::Deflated
        ) {
            return Err(format!("unsupported ZIP compression in {name}").into());
        }
        let key = archive_key(&name)?;
        if !part.is_dir() && files.insert(key, i).is_some() {
            return Err(format!("ambiguous package part {name}").into());
        }
    }
    Ok(files)
}

#[derive(Default)]
struct Plan {
    remove: HashSet<String>,
    rewrite: HashMap<String, Vec<u8>>,
    removed_media: usize,
    removed_fonts: usize,
    compressed: HashMap<String, (Option<String>, Range<u64>)>,
    image_store: Option<File>,
    posters: HashMap<String, (String, Vec<u8>)>,
}

struct Relationships {
    part: String,
    owner: Option<String>,
    xml: Xml,
    drops: Vec<Range<usize>>,
    image_links: Vec<(Range<usize>, String)>,
    drop_ids: HashSet<String>,
    kept_media_ids: HashSet<String>,
    images: HashSet<String>,
    videos: HashMap<String, String>,
    ids: HashSet<String>,
}

fn plan<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    files: &HashMap<String, usize>,
    options: Options,
) -> Result<Plan> {
    let manifest_key = CONTENT_TYPES.to_ascii_lowercase();
    let manifest = read_xml(
        archive,
        *files
            .get(&manifest_key)
            .ok_or("missing [Content_Types].xml")?,
    )?;
    let doc = manifest.parse()?;
    let (overrides, defaults) = content_types(doc.root_element())?;
    let mime = |name: &str| {
        overrides
            .get(name)
            .map(|n| n.attribute("ContentType").unwrap())
            .or_else(|| {
                let ext = name.rsplit('/').next()?.rsplit_once('.')?.1;
                defaults.get(ext).copied()
            })
    };
    let mut media: HashSet<_> = files
        .keys()
        .filter(|name| mime(name).is_some_and(is_av))
        .cloned()
        .collect();
    let mut fonts: HashSet<_> = files
        .keys()
        .filter(|name| {
            options.remove_fonts
                && name.starts_with("ppt/fonts/")
                && (matches!(
                    name.rsplit('.').next(),
                    Some("fntdata" | "odttf" | "ttf" | "otf" | "eot")
                ) || mime(name)
                    .is_some_and(|m| m.starts_with("font/") || m == "application/x-fontdata"))
        })
        .cloned()
        .collect();
    let mut presentation = None;
    let mut image_targets = HashSet::new();
    let mut protected = HashSet::new();
    let mut kept_targets = HashSet::new();
    let mut relationships = Vec::new();
    let mut signed = false;

    for (name, index) in files {
        let Some(owner) = relationship_owner(name) else {
            continue;
        };
        if let Some(owner) = &owner
            && !files.contains_key(owner)
        {
            return Err(format!("relationship part {name} has no owner").into());
        }
        let xml = read_xml(archive, *index)?;
        let rel_doc = xml.parse()?;
        let root = rel_doc.root_element();
        require_tag(root, REL_NS, "Relationships", name)?;
        let mut ids = HashSet::new();
        let mut drops = Vec::new();
        let mut image_links = Vec::new();
        let mut drop_ids = HashSet::new();
        let mut images = HashSet::new();
        let mut videos = HashMap::new();
        let mut kept_media_ids = HashSet::new();
        for node in root.children().filter(Node::is_element) {
            require_tag(node, REL_NS, "Relationship", name)?;
            let id = required(node, "Id", name)?;
            if !ids.insert(id.to_owned()) {
                return Err(format!("duplicate relationship {id} in {name}").into());
            }
            let kind = required(node, "Type", name)?;
            let target = required(node, "Target", name)?;
            let av = is_media_rel(kind);
            match node.attribute("TargetMode") {
                Some("External") => {
                    if has_office_type(kind, "image") {
                        images.insert(id.to_owned());
                    }
                    if av {
                        kept_media_ids.insert(id.to_owned());
                    }
                    continue;
                }
                None | Some("Internal") => {}
                Some(mode) => return Err(format!("invalid TargetMode {mode} in {name}").into()),
            }
            let target =
                resolve_target(owner.as_deref(), target).map_err(|e| format!("{name}: {e}"))?;
            signed |= kind.starts_with(
                "http://schemas.openxmlformats.org/package/2006/relationships/digital-signature/",
            );
            if owner.is_none()
                && has_office_type(kind, "officeDocument")
                && files.contains_key(&target)
                && mime(&target) == Some(PPTX_MIME)
            {
                presentation = Some(target.clone());
            }
            if options.remove_fonts
                && has_office_type(kind, "font")
                && owner.as_deref().is_some_and(|p| mime(p) == Some(PPTX_MIME))
            {
                drops.push(node.range());
                if files.contains_key(&target) {
                    fonts.insert(target);
                }
            } else if av {
                if has_office_type(kind, "video")
                    || (!has_office_type(kind, "audio")
                        && (mime(&target)
                            .is_some_and(|m| m.to_ascii_lowercase().starts_with("video/"))
                            || matches!(
                                target.rsplit('.').next(),
                                Some(
                                    "mp4"
                                        | "mov"
                                        | "wmv"
                                        | "avi"
                                        | "m4v"
                                        | "webm"
                                        | "mkv"
                                        | "mpg"
                                        | "mpeg"
                                )
                            )))
                {
                    videos.insert(id.to_owned(), target.clone());
                }
                drops.push(node.range());
                drop_ids.insert(id.to_owned());
                if files.contains_key(&target) {
                    media.insert(target);
                }
            } else {
                if has_office_type(kind, "image") && files.contains_key(&target) {
                    images.insert(id.to_owned());
                    if options.compress_images && target.starts_with("ppt/media/") {
                        let attr = node.attribute_node("Target").unwrap();
                        if attr.value().contains('#') {
                            protected.insert(target.clone());
                        }
                        image_links.push((attr.range_value(), target.clone()));
                        image_targets.insert(target.clone());
                    }
                } else {
                    protected.insert(target.clone());
                }
                kept_targets.insert(target);
            }
        }
        if !drops.is_empty() || !image_links.is_empty() {
            relationships.push(Relationships {
                part: name.clone(),
                owner,
                xml,
                drops,
                image_links,
                drop_ids,
                kept_media_ids,
                images,
                videos,
                ids,
            });
        }
    }
    if presentation.is_none() {
        return Err("input is not a standard .pptx presentation".into());
    }
    let mut result = Plan::default();
    media.retain(|name| !kept_targets.contains(name));
    fonts.retain(|name| !kept_targets.contains(name));
    if signed
        && (!media.is_empty()
            || !fonts.is_empty()
            || relationships.iter().any(|r| !r.drops.is_empty()))
    {
        return Err(
            "the presentation is digitally signed; editing would invalidate its signature".into(),
        );
    }

    result.removed_media = media.len();
    result.removed_fonts = fonts.len();
    for name in media.into_iter().chain(fonts) {
        let (dir, file) = name
            .rsplit_once('/')
            .map_or(("", name.as_str()), |(d, f)| (d, f));
        let sidecar = if dir.is_empty() {
            format!("_rels/{file}.rels")
        } else {
            format!("{dir}/_rels/{file}.rels")
        };
        if files.contains_key(&sidecar) {
            result.remove.insert(sidecar);
        }
        result.remove.insert(name);
    }
    let overrides_to_remove: Vec<_> = result
        .remove
        .iter()
        .filter_map(|name| overrides.get(name).map(Node::range))
        .collect();
    let mut manifest_edits = deletions(overrides_to_remove);
    // Remove unused PowerPoint font defaults without disturbing other document parts.
    if options.remove_fonts && result.removed_fonts > 0 {
        for node in doc
            .root_element()
            .children()
            .filter(|n| n.has_tag_name((CT_NS, "Default")))
        {
            let extension = node.attribute("Extension").unwrap().to_ascii_lowercase();
            if matches!(
                extension.as_str(),
                "fntdata" | "odttf" | "ttf" | "otf" | "eot"
            ) && !files.keys().any(|name| {
                !result.remove.contains(name)
                    && name
                        .rsplit_once('.')
                        .is_some_and(|(_, ext)| ext == extension)
            }) {
                manifest_edits.push((node.range(), String::new()));
            }
        }
    }
    let mut image_number = 0;
    for name in image_targets {
        if protected.contains(&name) || result.remove.contains(&name) {
            continue;
        }
        let Some(format) = image::ImageFormat::from_path(&name).ok() else {
            continue;
        };
        if !matches!(
            format,
            image::ImageFormat::Jpeg | image::ImageFormat::Png | image::ImageFormat::Bmp
        ) {
            continue;
        }
        let part = archive.by_index(files[&name])?;
        let stored = part.compressed_size();
        if stored < 1024 || part.size() > pictures::MAX_FILE {
            continue;
        }
        let mut input = Vec::new();
        part.take(pictures::MAX_FILE + 1).read_to_end(&mut input)?;
        if input.len() as u64 > pictures::MAX_FILE {
            continue;
        }
        let Some(pic) = pictures::optimize(&input, format) else {
            continue;
        };
        if pic.data.len() as u64 + 256 >= stored {
            continue;
        }
        let rename = if pic.format != format {
            let path = loop {
                image_number += 1;
                let path = format!("ppt/media/squashed{image_number}.{}", pic.extension());
                if !files.contains_key(&path) && !overrides.contains_key(&path) {
                    break path;
                }
            };
            if let Some(old) = overrides.get(&name) {
                manifest_edits.push((old.range(), String::new()));
            }
            let content = pic.format.to_mime_type();
            if mime(&path) != Some(content) {
                let end = manifest.text[..doc.root_element().range().end]
                    .rfind("</")
                    .ok_or("invalid manifest")?;
                manifest_edits.push((
                    end..end,
                    format!(
                        r#"<Override xmlns="{CT_NS}" PartName="/{path}" ContentType="{content}"/>"#
                    ),
                ));
            }
            Some(path)
        } else {
            None
        };
        // One seekable store bounds both memory and open file count for large decks.
        let store = match &mut result.image_store {
            Some(store) => store,
            None => result.image_store.insert(tempfile::tempfile()?),
        };
        let start = store.stream_position()?;
        store.write_all(&pic.data)?;
        result
            .compressed
            .insert(name, (rename, start..start + pic.data.len() as u64));
    }
    let mut number = 0;
    for mut rel in relationships {
        if result.remove.contains(&rel.part) {
            continue;
        }
        let mut additions = String::new();
        if !rel.drop_ids.is_empty()
            && let Some(owner) = &rel.owner
        {
            let xml = read_xml(archive, files[owner])?;
            let mut next_id = 0;
            let mut make_image = |video: &str, ns: &str| -> Result<String> {
                if !result.posters.contains_key(video) {
                    let index = *files
                        .get(video)
                        .ok_or_else(|| format!("missing embedded video {video}"))?;
                    let jpeg = frame::extract(archive.by_index(index)?, video)
                        .map_err(|e| format!("{video}: {e}"))?;
                    let jpeg = if options.compress_images {
                        pictures::optimize(&jpeg, image::ImageFormat::Jpeg).map_or(jpeg, |p| p.data)
                    } else {
                        jpeg
                    };
                    let path = loop {
                        number += 1;
                        let path = format!("ppt/media/poster{number}.jpg");
                        if !files.contains_key(&path) && !overrides.contains_key(&path) {
                            break path;
                        }
                    };
                    if mime(&path) != Some("image/jpeg") {
                        let end = manifest.text[..doc.root_element().range().end]
                            .rfind("</")
                            .ok_or("invalid manifest")?;
                        manifest_edits.push((end..end,format!(r#"<Override xmlns="{CT_NS}" PartName="/{path}" ContentType="image/jpeg"/>"#)));
                    }
                    result.posters.insert(video.to_owned(), (path, jpeg));
                }
                let id = loop {
                    next_id += 1;
                    let id = format!("rIdPoster{next_id}");
                    if rel.ids.insert(id.clone()) {
                        break id;
                    }
                };
                let path = &result.posters[video].0;
                additions.push_str(&format!(r#"<Relationship xmlns="{REL_NS}" Id="{id}" Type="{ns}/image" Target="/{path}"/>"#));
                Ok(id)
            };
            if let Some(updated) = edit_owner(
                &xml,
                &rel.drop_ids,
                &rel.kept_media_ids,
                &rel.images,
                &rel.videos,
                &mut make_image,
            )
            .map_err(|e| format!("{owner}: {e}"))?
            {
                result.rewrite.insert(owner.clone(), updated);
            }
        }
        let mut edits = deletions(rel.drops);
        if !additions.is_empty() {
            edits[0].1 = additions;
        }
        for (range, name) in rel.image_links {
            if let Some((Some(new_name), _)) = result.compressed.get(&name) {
                edits.push((range, format!("/{new_name}")));
            }
        }
        if !edits.is_empty() {
            result.rewrite.insert(rel.part, rel.xml.edited(edits));
        }
    }
    if options.remove_fonts
        && let Some(owner) = presentation
    {
        let xml = if let Some(bytes) = result.rewrite.get(&owner) {
            Xml::decode(bytes.clone())?
        } else {
            read_xml(archive, files[&owner])?
        };
        let presentation_doc = xml.parse()?;
        let root = presentation_doc.root_element();
        let mut edits = Vec::new();
        if is_p(root, "presentation") {
            for list in root.children().filter(|&n| is_p(n, "embeddedFontLst")) {
                edits.push((list.range(), String::new()));
            }
            for key in ["embedTrueTypeFonts", "saveSubsetFonts"] {
                if let Some(attr) = root.attribute_node(key) {
                    edits.push((attr.range(), String::new()));
                }
            }
        }
        if !edits.is_empty() {
            result.rewrite.insert(owner, xml.edited(edits));
        }
    }
    if signed && (!result.compressed.is_empty() || !result.rewrite.is_empty()) {
        return Err(
            "the presentation is digitally signed; editing would invalidate its signature".into(),
        );
    }
    if !manifest_edits.is_empty() {
        result
            .rewrite
            .insert(manifest_key, manifest.edited(manifest_edits));
    }
    Ok(result)
}

type ContentTypes<'a, 'input> = (HashMap<String, Node<'a, 'input>>, HashMap<String, &'a str>);

fn content_types<'a, 'input>(root: Node<'a, 'input>) -> Result<ContentTypes<'a, 'input>> {
    require_tag(root, CT_NS, "Types", CONTENT_TYPES)?;
    let mut overrides = HashMap::new();
    let mut defaults = HashMap::new();
    for node in root.children().filter(Node::is_element) {
        let mime = required(node, "ContentType", CONTENT_TYPES)?;
        if node.has_tag_name((CT_NS, "Override")) {
            let name = required(node, "PartName", CONTENT_TYPES)?;
            if !name.starts_with('/')
                || overrides
                    .insert(resolve_target(None, name)?, node)
                    .is_some()
            {
                return Err(format!("invalid or duplicate content type override {name}").into());
            }
        } else if node.has_tag_name((CT_NS, "Default")) {
            let ext = required(node, "Extension", CONTENT_TYPES)?;
            if defaults.insert(ext.to_ascii_lowercase(), mime).is_some() {
                return Err(format!("duplicate default content type for {ext}").into());
            }
        } else {
            return Err("unexpected element in [Content_Types].xml".into());
        }
    }
    Ok((overrides, defaults))
}

fn require_tag(node: Node, ns: &str, tag: &str, part: &str) -> Result<()> {
    if !node.has_tag_name((ns, tag)) {
        return Err(format!("expected {tag} in {part}").into());
    }
    Ok(())
}

fn required<'a>(node: Node<'a, '_>, attribute: &str, part: &str) -> Result<&'a str> {
    node.attribute(attribute)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("missing {attribute} in {part}").into())
}

fn has_office_type(kind: &str, name: &str) -> bool {
    kind.rsplit_once('/')
        .is_some_and(|(ns, local)| OFFICE_REL.contains(&ns) && local == name)
}

fn is_media_rel(kind: &str) -> bool {
    kind == OFFICE_MEDIA_REL
        || ["audio", "video", "media"]
            .iter()
            .any(|name| has_office_type(kind, name))
}

fn is_av(mime: &str) -> bool {
    mime.split_once('/').is_some_and(|(kind, _)| {
        kind.eq_ignore_ascii_case("audio") || kind.eq_ignore_ascii_case("video")
    })
}

fn relationship_owner(name: &str) -> Option<Option<String>> {
    if name == "_rels/.rels" {
        return Some(None);
    }
    let (dir, file) = name.rsplit_once('/')?;
    let filename = file.strip_suffix(".rels")?;
    if dir == "_rels" {
        Some(Some(filename.to_owned()))
    } else {
        dir.strip_suffix("/_rels")
            .map(|parent| Some(format!("{parent}/{filename}")))
    }
}

fn archive_key(name: &str) -> Result<String> {
    let name = name.strip_suffix('/').unwrap_or(name);
    name.split('/')
        .map(|segment| {
            let segment = decode_segment(segment)?;
            if matches!(segment.as_str(), "" | "." | "..") {
                return Err(format!("invalid ZIP part name {name}").into());
            }
            Ok(segment)
        })
        .collect::<Result<Vec<_>>>()
        .map(|parts| parts.join("/"))
}

fn resolve_target(owner: Option<&str>, target: &str) -> Result<String> {
    let path = target.split('#').next().unwrap();
    if path.is_empty() {
        return owner
            .map(str::to_owned)
            .ok_or_else(|| "empty package relationship target".into());
    }
    let (base, path) = if let Some(path) = path.strip_prefix('/') {
        ("", path)
    } else {
        (
            owner
                .and_then(|s| s.rsplit_once('/'))
                .map_or("", |(base, _)| base),
            path,
        )
    };
    let mut parts: Vec<String> = base
        .split('/')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    for segment in path.split('/') {
        match decode_segment(segment)?.as_str() {
            "." => {}
            ".." if parts.pop().is_some() => {}
            "" | ".." => return Err(format!("invalid relationship target {target}").into()),
            name => parts.push(name.to_owned()),
        }
    }
    if parts.is_empty() {
        return Err(format!("invalid relationship target {target}").into());
    }
    Ok(parts.join("/"))
}

fn decode_segment(segment: &str) -> Result<String> {
    if segment.contains(['?', '#', ':']) {
        return Err(format!("invalid part name segment {segment}").into());
    }
    let bytes = segment.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        let byte = if b == b'%' {
            let hex = |position: usize| bytes.get(position).and_then(|b| (*b as char).to_digit(16));
            let (Some(hi), Some(lo)) = (hex(i + 1), hex(i + 2)) else {
                return Err(format!("invalid percent escape in {segment}").into());
            };
            i += 3;
            (hi * 16 + lo) as u8
        } else {
            i += 1;
            b
        };
        if byte.is_ascii_control() || matches!(byte, b'/' | b'\\') {
            return Err(format!("invalid part name segment {segment}").into());
        }
        decoded.push(byte.to_ascii_lowercase());
    }
    Ok(String::from_utf8(decoded)?)
}

struct Xml {
    text: String,
    encoding: XmlEncoding,
    bom: bool,
}

#[derive(Clone, Copy)]
enum XmlEncoding {
    Utf8,
    Utf16Le,
    Utf16Be,
}

fn read_xml<R: Read + Seek>(archive: &mut ZipArchive<R>, index: usize) -> Result<Xml> {
    let part = archive.by_index(index)?;
    let name = part.name()?.into_owned();
    if part.size() > MAX_XML_BYTES {
        return Err(format!("XML part {name} exceeds the 32 MiB limit").into());
    }
    let mut data = Vec::new();
    part.take(MAX_XML_BYTES + 1).read_to_end(&mut data)?;
    if data.len() as u64 > MAX_XML_BYTES {
        return Err(format!("XML part {name} exceeds the 32 MiB limit").into());
    }
    Xml::decode(data).map_err(|e| format!("{name}: {e}").into())
}

type Edit = (Range<usize>, String);

fn deletions(ranges: Vec<Range<usize>>) -> Vec<Edit> {
    ranges
        .into_iter()
        .map(|range| (range, String::new()))
        .collect()
}

impl Xml {
    fn decode(mut data: Vec<u8>) -> Result<Self> {
        use XmlEncoding::*;
        let (encoding, bom, skip) = match data.as_slice() {
            [0xEF, 0xBB, 0xBF, ..] => (Utf8, true, 3),
            [0xFF, 0xFE, ..] => (Utf16Le, true, 2),
            [0xFE, 0xFF, ..] => (Utf16Be, true, 2),
            [0x3C, 0, ..] => (Utf16Le, false, 0),
            [0, 0x3C, ..] => (Utf16Be, false, 0),
            _ => (Utf8, false, 0),
        };
        let text = match encoding {
            Utf8 => {
                data.drain(..skip);
                String::from_utf8(data)?
            }
            Utf16Le | Utf16Be => {
                let (chunks, remainder) = data[skip..].as_chunks::<2>();
                if !remainder.is_empty() {
                    return Err("invalid UTF-16 XML length".into());
                }
                let units: Vec<_> = chunks
                    .iter()
                    .map(|&bytes| match encoding {
                        Utf16Le => u16::from_le_bytes(bytes),
                        _ => u16::from_be_bytes(bytes),
                    })
                    .collect();
                String::from_utf16(&units)?
            }
        };
        Ok(Self {
            text,
            encoding,
            bom,
        })
    }

    fn parse(&self) -> Result<Document<'_>> {
        Ok(Document::parse_with_options(
            &self.text,
            roxmltree::ParsingOptions {
                nodes_limit: 500_000,
                ..Default::default()
            },
        )?)
    }

    fn edited(&self, mut ranges: Vec<Edit>) -> Vec<u8> {
        ranges.sort_unstable_by_key(|(range, _)| (range.start, std::cmp::Reverse(range.end)));
        let mut text = String::with_capacity(self.text.len());
        let mut cursor = 0;
        for (range, replacement) in ranges {
            if range.start < cursor {
                continue;
            }
            if cursor < range.start {
                text.push_str(&self.text[cursor..range.start]);
            }
            text.push_str(&replacement);
            cursor = range.end;
        }
        text.push_str(&self.text[cursor..]);

        use XmlEncoding::*;
        match self.encoding {
            Utf8 if !self.bom => text.into_bytes(),
            Utf8 => [b"\xef\xbb\xbf".as_slice(), text.as_bytes()].concat(),
            Utf16Le | Utf16Be => {
                let mut bytes = Vec::with_capacity(text.len() * 2 + 2);
                for unit in self
                    .bom
                    .then_some(0xFEFF)
                    .into_iter()
                    .chain(text.encode_utf16())
                {
                    bytes.extend(match self.encoding {
                        Utf16Le => unit.to_le_bytes(),
                        _ => unit.to_be_bytes(),
                    });
                }
                bytes
            }
        }
    }
}

fn in_namespace(node: Node, allowed: &[&str]) -> bool {
    node.is_element()
        && node
            .tag_name()
            .namespace()
            .is_some_and(|ns| allowed.contains(&ns))
}

fn is_p(node: Node, tag: &str) -> bool {
    in_namespace(node, &P_NS) && node.tag_name().name() == tag
}

fn is_a(node: Node, tag: &str) -> bool {
    in_namespace(node, &A_NS) && node.tag_name().name() == tag
}

fn is_media_element(node: Node) -> bool {
    (in_namespace(node, &A_NS)
        && matches!(
            node.tag_name().name(),
            "audioFile" | "videoFile" | "quickTimeFile" | "wavAudioFile" | "snd"
        ))
        || node.has_tag_name((P14_NS, "media"))
        || (in_namespace(node, &P_NS) && matches!(node.tag_name().name(), "snd" | "sndTgt"))
}

fn references_any(node: Node, ids: &HashSet<String>) -> bool {
    node.attributes().any(|attr| {
        attr.namespace().is_some_and(|ns| OFFICE_REL.contains(&ns)) && ids.contains(attr.value())
    })
}

fn is_media_time_node(node: Node) -> bool {
    is_p(node, "video") || is_p(node, "audio")
}

fn edit_owner(
    xml: &Xml,
    drops: &HashSet<String>,
    kept_media: &HashSet<String>,
    images: &HashSet<String>,
    videos: &HashMap<String, String>,
    make_image: &mut impl FnMut(&str, &str) -> Result<String>,
) -> Result<Option<Vec<u8>>> {
    let doc = xml.parse()?;
    let mut removed = HashSet::<NodeId>::new();
    let mut pictures = HashSet::new();
    for node in doc.descendants().filter(Node::is_element) {
        if !references_any(node, drops) {
            continue;
        }
        let media = is_media_element(node);
        if !media && !is_a(node, "hlinkClick") && !is_a(node, "hlinkHover") {
            return Err(
                format!("unsupported media reference on {}", node.tag_name().name()).into(),
            );
        }
        if references_any(node, kept_media) {
            return Err("media element combines external and embedded references".into());
        }
        let container = node
            .ancestors()
            .skip(1)
            .find(|&ancestor| is_media_time_node(ancestor) || is_p(ancestor, "stSnd"));
        removed.insert(container.unwrap_or(node).id());
        if media && let Some(pic) = node.ancestors().find(|&ancestor| is_p(ancestor, "pic")) {
            pictures.insert(pic.id());
        }
    }

    // Keep static pictures and their shape IDs. Drop playback-only actions and
    // audio/video timing nodes attached to those pictures, leaving other animations.
    let mut edits = Vec::new();
    let mut shape_ids = HashSet::new();
    for pic in pictures.into_iter().filter_map(|id| doc.get_node(id)) {
        if pic
            .descendants()
            .any(|n| is_media_element(n) && references_any(n, kept_media))
        {
            continue;
        }
        if let Some(edit) = missing_poster(pic, images, videos, make_image)? {
            edits.push(edit);
        }
        for prop in pic
            .children()
            .filter(|&n| is_p(n, "nvPicPr"))
            .flat_map(|n| n.children().filter(|&n| is_p(n, "cNvPr")))
        {
            if let Some(id) = prop.attribute("id") {
                shape_ids.insert(id);
            }
            for action in prop
                .children()
                .filter(|&n| is_a(n, "hlinkClick") || is_a(n, "hlinkHover"))
            {
                if action
                    .attribute("action")
                    .is_some_and(|a| a.split('?').next() == Some("ppaction://media"))
                {
                    removed.insert(action.id());
                }
            }
        }
    }
    for timing in doc.descendants().filter(|&n| is_media_time_node(n)) {
        if timing
            .children()
            .filter(|&n| is_p(n, "cMediaNode"))
            .flat_map(|n| n.children().filter(|&n| is_p(n, "tgtEl")))
            .flat_map(|n| n.children().filter(|&n| is_p(n, "spTgt")))
            .any(|node| {
                node.attribute("spid")
                    .is_some_and(|id| shape_ids.contains(id))
            })
        {
            removed.insert(timing.id());
        }
    }

    // Clean up optional wrappers that became empty after a removal.
    let mut wrappers: Vec<_> = doc
        .descendants()
        .filter(|&n| {
            (in_namespace(n, &P_NS) || in_namespace(n, &A_NS))
                && matches!(
                    n.tag_name().name(),
                    "ext" | "extLst" | "sndAc" | "childTnLst" | "subTnLst" | "tnLst"
                )
        })
        .collect();
    while let Some(wrapper) = wrappers.pop() {
        let mut children = wrapper.children().filter(Node::is_element).peekable();
        if children.peek().is_some() && children.all(|node| removed.contains(&node.id())) {
            removed.insert(wrapper.id());
        }
    }
    if removed.is_empty() {
        return Ok(None);
    }
    edits.extend(
        removed
            .into_iter()
            .filter_map(|id| doc.get_node(id))
            .map(|n| (n.range(), String::new())),
    );
    Ok(Some(xml.edited(edits)))
}

fn missing_poster(
    pic: Node,
    images: &HashSet<String>,
    videos: &HashMap<String, String>,
    make_image: &mut impl FnMut(&str, &str) -> Result<String>,
) -> Result<Option<Edit>> {
    let fill = pic.children().find(|&n| is_p(n, "blipFill"));
    if fill.is_some_and(|f| {
        f.descendants()
            .any(|n| is_a(n, "blip") && references_any(n, images))
    }) {
        return Ok(None);
    }
    let video = pic
        .descendants()
        .filter(|&n| is_media_element(n))
        .flat_map(|n| n.attributes())
        .filter(|a| a.namespace().is_some_and(|ns| OFFICE_REL.contains(&ns)))
        .find_map(|a| videos.get(a.value()));
    let Some(video) = video else { return Ok(None) };
    let variant = usize::from(pic.tag_name().namespace() == Some(P_NS[1]));
    let (p, a, r) = (P_NS[variant], A_NS[variant], OFFICE_REL[variant]);
    let range = if let Some(fill) = fill {
        fill.range()
    } else {
        let end = pic
            .children()
            .find(|&n| is_p(n, "nvPicPr"))
            .ok_or("video picture has no nonvisual properties")?
            .range()
            .end;
        end..end
    };
    let id = make_image(video, r)?;
    Ok(Some((
        range,
        format!(
            r#"<p:blipFill xmlns:p="{p}" xmlns:a="{a}" xmlns:r="{r}"><a:blip r:embed="{id}"/><a:stretch><a:fillRect/></a:stretch></p:blipFill>"#
        ),
    )))
}
