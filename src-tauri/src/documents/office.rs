//! Documents bureautiques : lire le texte d’un classeur (xlsx, xls, xlsb, ods) ou d’une présentation PowerPoint
//! (.pptx), et produire un document Word (.docx) ou une présentation (.pptx).
//!
//! Les classeurs se lisent avec calamine. Word et PowerPoint sont des archives zip de XML (OOXML) : Alfred les lit et
//! les écrit lui-même, sans dépendance de plus. Les documents produits reprennent les blocs du PDF (`document_blocks::Block`).

use std::io::{Read, Write};

use quick_xml::events::Event;
use serde::Deserialize;
use serde_json::Value;

use crate::kernel::document_blocks::Block;
use crate::kernel::error::{AppError, AppResult};

// ---------------------------------------------------------------------------------------------------------------
// Lecture
// ---------------------------------------------------------------------------------------------------------------

/// Au-delà, un fichier d’une archive n’est pas lu (une archive piégée peut annoncer des gigaoctets).
const MAX_PART: u64 = 64 * 1024 * 1024;

fn part(archive: &mut zip::ZipArchive<std::io::Cursor<&[u8]>>, name: &str) -> Option<String> {
    let mut text = String::new();
    archive.by_name(name).ok()?.take(MAX_PART).read_to_string(&mut text).ok()?;
    Some(text)
}

/// Nom local d’une balise, sans son préfixe (`a:t` → `t`).
fn local(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, local)| local)
}

fn attribute(event: &quick_xml::events::BytesStart, name: &str) -> Option<String> {
    event
        .attributes()
        .flatten()
        .find(|attr| attr.key.as_ref() == name)
        .and_then(|attr| attr.normalized_value(quick_xml::XmlVersion::Implicit1_0).ok().map(|value| value.into_owned()))
}

/// Texte d’un dessin DrawingML (diapositive, notes) : un paragraphe par ligne, cellules d’un tableau séparées par une
/// tabulation. Les champs (`a:fld`, le numéro de la diapositive) sont omis.
fn drawing_text(xml: &str) -> String {
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut out = String::new();
    let mut in_text = false;
    let mut in_field = 0usize;
    let mut in_cell = false;
    let mut line = String::new();
    let flush = |line: &mut String, out: &mut String| {
        let trimmed = line.trim_end();
        if !trimmed.is_empty() {
            out.push_str(trimmed);
            out.push('\n');
        }
        line.clear();
    };
    loop {
        match reader.read_event() {
            Ok(Event::Start(event)) => match local(event.name().as_ref()) {
                "t" => in_text = true,
                "fld" => in_field += 1,
                "tc" => in_cell = true,
                _ => {}
            },
            Ok(Event::Empty(event)) => {
                if local(event.name().as_ref()) == "br" {
                    if in_cell {
                        line.push(' ');
                    } else {
                        flush(&mut line, &mut out);
                    }
                }
            }
            Ok(Event::End(event)) => match local(event.name().as_ref()) {
                "t" => in_text = false,
                "fld" => in_field = in_field.saturating_sub(1),
                // Les paragraphes d’une cellule restent sur la ligne de sa rangée.
                "p" if in_cell => {
                    if !line.is_empty() && !line.ends_with(['\t', ' ']) {
                        line.push(' ');
                    }
                }
                "p" => flush(&mut line, &mut out),
                "tc" => {
                    while line.ends_with(' ') {
                        line.pop();
                    }
                    line.push('\t');
                    in_cell = false;
                }
                "tr" => {
                    while line.ends_with('\t') {
                        line.pop();
                    }
                    flush(&mut line, &mut out);
                }
                _ => {}
            },
            Ok(Event::Text(text)) if in_text && in_field == 0 => line.push_str(&text.xml10_content()),
            Ok(Event::GeneralRef(entity)) if in_text && in_field == 0 => {
                let decoded = match entity.resolve_char_ref() {
                    Ok(Some(c)) => Some(c),
                    _ => match entity.into_inner().as_ref() {
                        "amp" => Some('&'),
                        "lt" => Some('<'),
                        "gt" => Some('>'),
                        "quot" => Some('"'),
                        "apos" => Some('\''),
                        _ => None,
                    },
                };
                if let Some(c) = decoded {
                    line.push(c);
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    flush(&mut line, &mut out);
    out.trim_end().to_string()
}

/// Relations d’une partie (`_rels/*.rels`) : identifiant → (type, cible).
fn relations(xml: &str) -> Vec<(String, String, String)> {
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut out = Vec::new();
    loop {
        match reader.read_event() {
            Ok(Event::Empty(event) | Event::Start(event)) if local(event.name().as_ref()) == "Relationship" => {
                if let (Some(id), Some(kind), Some(target)) =
                    (attribute(&event, "Id"), attribute(&event, "Type"), attribute(&event, "Target"))
                {
                    out.push((id, kind, target));
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}

/// Chemin d’une cible relative à un dossier de l’archive (`ppt/slides` + `../notesSlides/n1.xml`).
fn resolve(dir: &str, target: &str) -> String {
    if let Some(absolute) = target.strip_prefix('/') {
        return absolute.to_string();
    }
    let mut parts: Vec<&str> = dir.split('/').filter(|part| !part.is_empty()).collect();
    for piece in target.split('/') {
        match piece {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            other => parts.push(other),
        }
    }
    parts.join("/")
}

/// Texte d’une présentation PowerPoint (.pptx), diapositive par diapositive dans l’ordre de la présentation, avec
/// ses notes. Rend les diapositives.
pub fn pptx_slides(bytes: &[u8]) -> AppResult<Vec<String>> {
    let unreadable = || AppError::new("Cette présentation est illisible (.pptx attendu, pas .ppt).");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|_| unreadable())?;
    let presentation = part(&mut archive, "ppt/presentation.xml").ok_or_else(unreadable)?;
    let links = relations(&part(&mut archive, "ppt/_rels/presentation.xml.rels").unwrap_or_default());
    // L’ordre des diapositives : celui de `p:sldIdLst`, pas celui des noms de fichiers.
    let mut order = Vec::new();
    let mut reader = quick_xml::Reader::from_str(&presentation);
    loop {
        match reader.read_event() {
            Ok(Event::Empty(event) | Event::Start(event)) if local(event.name().as_ref()) == "sldId" => {
                if let Some(id) = attribute(&event, "r:id") {
                    if let Some((_, _, target)) = links.iter().find(|(rel, _, _)| *rel == id) {
                        order.push(resolve("ppt", target));
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    let mut slides = Vec::new();
    for path in order {
        let Some(xml) = part(&mut archive, &path) else { continue };
        let mut text = drawing_text(&xml);
        let (dir, file) = path.rsplit_once('/').unwrap_or(("", path.as_str()));
        let rels = part(&mut archive, &format!("{dir}/_rels/{file}.rels")).unwrap_or_default();
        let notes = relations(&rels)
            .into_iter()
            .find(|(_, kind, _)| kind.ends_with("/notesSlide"))
            .and_then(|(_, _, target)| part(&mut archive, &resolve(dir, &target)))
            .map(|xml| drawing_text(&xml))
            .filter(|notes| !notes.trim().is_empty());
        if let Some(notes) = notes {
            text.push_str("\n\nNotes : ");
            text.push_str(&notes);
        }
        slides.push(text);
    }
    Ok(slides)
}

fn spreadsheet_cell(data: &calamine::Data) -> String {
    use calamine::{Data, DataType};
    match data {
        Data::DateTime(date) if !date.is_duration() => match data.as_datetime() {
            Some(moment) if moment.time() == chrono::NaiveTime::MIN => moment.format("%d/%m/%Y").to_string(),
            Some(moment) => moment.format("%d/%m/%Y %H:%M").to_string(),
            None => data.to_string(),
        },
        Data::Bool(flag) => (if *flag { "VRAI" } else { "FAUX" }).to_string(),
        // Une tabulation ou un retour dans une cellule casserait les colonnes du texte.
        Data::String(text) => text.replace(['\t', '\n', '\r'], " "),
        other => other.to_string(),
    }
}

/// Une feuille d’un classeur lu.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct SheetText {
    pub name: String,
    pub text: String,
}

/// Texte d’un classeur (xlsx, xlsm, xls, xlsb, ods) : une ligne par rangée, cellules séparées par une tabulation,
/// les rangées vides omises. Les dates s’écrivent en jour/mois/année. Lu dans un processus à part : un .xls abîmé fait
/// paniquer calamine, et la lecture des fichiers en arrière-plan fermait alors Alfred à chaque ouverture.
#[cfg(not(test))]
pub fn spreadsheet_sheets(bytes: &[u8]) -> AppResult<Vec<SheetText>> {
    use crate::platform::isolated::{read, Failure};
    let unreadable = || AppError::new("Ce classeur est illisible (xlsx, xls, xlsb ou ods attendu).");
    let reply = read(READ_SPREADSHEET_FLAG, bytes.to_vec(), SPREADSHEET_TIMEOUT).map_err(|failure| match failure {
        Failure::Crashed => unreadable(),
        Failure::TooLong => AppError::new("Ce classeur est trop long à lire : lecture arrêtée après 90 secondes."),
        Failure::Told(message) => AppError::new(message),
    })?;
    serde_json::from_slice(&reply).map_err(|_| unreadable())
}

#[cfg(test)]
pub fn spreadsheet_sheets(bytes: &[u8]) -> AppResult<Vec<SheetText>> {
    spreadsheet_sheets_in_process(bytes)
}

/// Option de ligne de commande : le processus lit un classeur sur son entrée et écrit ses feuilles en JSON.
pub const READ_SPREADSHEET_FLAG: &str = "--alfred-lire-classeur";
#[cfg(not(test))]
const SPREADSHEET_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(90);

/// Point d’entrée du processus de lecture d’un classeur : rend le code de sortie.
pub fn read_spreadsheet_from_stdin() -> i32 {
    use crate::platform::isolated;
    isolated::end_on_panic();
    isolated::answer(isolated::request().and_then(|bytes| Ok(serde_json::to_vec(&spreadsheet_sheets_in_process(&bytes)?)?)))
}

fn spreadsheet_sheets_in_process(bytes: &[u8]) -> AppResult<Vec<SheetText>> {
    use calamine::Reader;
    let mut workbook = calamine::open_workbook_auto_from_rs(std::io::Cursor::new(bytes))
        .map_err(|_| AppError::new("Ce classeur est illisible (xlsx, xls, xlsb ou ods attendu)."))?;
    let mut sheets = Vec::new();
    for name in workbook.sheet_names() {
        let range = workbook
            .worksheet_range(&name)
            .map_err(|error| AppError::new(format!("La feuille « {name} » est illisible : {error}")))?;
        let mut text = String::new();
        for row in range.rows() {
            let mut cells: Vec<String> = row.iter().map(spreadsheet_cell).collect();
            while cells.last().is_some_and(String::is_empty) {
                cells.pop();
            }
            if !cells.is_empty() {
                text.push_str(&cells.join("\t"));
                text.push('\n');
            }
        }
        sheets.push(SheetText { name, text: text.trim_end().to_string() });
    }
    Ok(sheets)
}

// ---------------------------------------------------------------------------------------------------------------
// Écriture : commun
// ---------------------------------------------------------------------------------------------------------------

/// Texte échappé pour un nœud ou un attribut XML ; les caractères interdits en XML 1.0 sont retirés.
fn esc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if (c as u32) < 0x20 || matches!(c, '\u{fffe}' | '\u{ffff}') => {}
            c => out.push(c),
        }
    }
    out
}

fn cell_text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        Value::Bool(flag) => (if *flag { "oui" } else { "non" }).to_string(),
        other => other.to_string(),
    }
}

fn core_properties(title: Option<&str>) -> String {
    // Date de production au format W3CDTF des propriétés du document.
    let now = crate::kernel::app_db::now();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:dcmitype="http://purl.org/dc/dcmitype/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><dc:title>{}</dc:title><dc:creator>Alfred</dc:creator><cp:lastModifiedBy>Alfred</cp:lastModifiedBy><dcterms:created xsi:type="dcterms:W3CDTF">{now}</dcterms:created><dcterms:modified xsi:type="dcterms:W3CDTF">{now}</dcterms:modified></cp:coreProperties>"#,
        esc(title.unwrap_or_default())
    )
}

fn package(parts: &[(String, String)]) -> AppResult<Vec<u8>> {
    let failed = |error: &dyn std::fmt::Display| AppError::new(format!("Le document n’a pas pu être écrit : {error}"));
    let mut buffer = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buffer);
        let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, content) in parts {
            zip.start_file(name.as_str(), options).map_err(|error| failed(&error))?;
            zip.write_all(content.as_bytes()).map_err(|error| failed(&error))?;
        }
        zip.finish().map_err(|error| failed(&error))?;
    }
    Ok(buffer.into_inner())
}

const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const DOCUMENT_RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn rels(links: &[(&str, &str, &str)]) -> String {
    let mut out = format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="{RELATIONSHIPS}">"#);
    for (id, kind, target) in links {
        let kind = if kind.starts_with("http") { (*kind).to_string() } else { format!("{DOCUMENT_RELATIONSHIPS}/{kind}") };
        out.push_str(&format!(r#"<Relationship Id="{id}" Type="{kind}" Target="{target}"/>"#));
    }
    out.push_str("</Relationships>");
    out
}

fn root_rels(main: &str) -> String {
    rels(&[
        ("rId1", "officeDocument", main),
        ("rId2", "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties", "docProps/core.xml"),
        ("rId3", "extended-properties", "docProps/app.xml"),
    ])
}

fn app_properties(application: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties" xmlns:vt="http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes"><Application>{application}</Application></Properties>"#
    )
}

// ---------------------------------------------------------------------------------------------------------------
// Word
// ---------------------------------------------------------------------------------------------------------------

/// Largeur du texte d’une page A4 à marges de 2 cm, en vingtièmes de point.
const DOCX_TEXT_WIDTH: u32 = 9638;

fn docx_run(text: &str, bold: bool) -> String {
    let props = if bold { "<w:rPr><w:b/></w:rPr>" } else { "" };
    let mut out = String::new();
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            out.push_str(&format!("<w:r>{props}<w:br/></w:r>"));
        }
        for (piece, chunk) in line.split('\t').enumerate() {
            if piece > 0 {
                out.push_str(&format!("<w:r>{props}<w:tab/></w:r>"));
            }
            if !chunk.is_empty() {
                out.push_str(&format!(r#"<w:r>{props}<w:t xml:space="preserve">{}</w:t></w:r>"#, esc(chunk)));
            }
        }
    }
    out
}

fn docx_paragraph(style: Option<&str>, extra: &str, text: &str, bold: bool) -> String {
    let style = style.map(|style| format!(r#"<w:pStyle w:val="{style}"/>"#)).unwrap_or_default();
    let props = if style.is_empty() && extra.is_empty() { String::new() } else { format!("<w:pPr>{style}{extra}</w:pPr>") };
    format!("<w:p>{props}{}</w:p>", docx_run(text, bold))
}

fn docx_table(columns: &[String], rows: &[Vec<Value>], widths: &[f32]) -> String {
    let count = columns.len().max(rows.iter().map(Vec::len).max().unwrap_or(0)).max(1);
    let weights: Vec<f32> = (0..count).map(|index| widths.get(index).copied().filter(|w| *w > 0.0).unwrap_or(1.0)).collect();
    let sum: f32 = weights.iter().sum();
    let twips: Vec<u32> = weights.iter().map(|weight| (weight / sum * DOCX_TEXT_WIDTH as f32).round() as u32).collect();
    let mut out = String::from(r#"<w:tbl><w:tblPr><w:tblStyle w:val="Tableau"/><w:tblW w:w="5000" w:type="pct"/><w:tblLayout w:type="fixed"/><w:tblLook w:val="04A0" w:firstRow="1" w:lastRow="0" w:firstColumn="0" w:lastColumn="0" w:noHBand="0" w:noVBand="1"/></w:tblPr><w:tblGrid>"#);
    for width in &twips {
        out.push_str(&format!(r#"<w:gridCol w:w="{width}"/>"#));
    }
    out.push_str("</w:tblGrid>");
    let cell = |text: &str, width: u32, bold: bool, right: bool, shade: bool| {
        let shade = if shade { r#"<w:shd w:val="clear" w:color="auto" w:fill="EFEFEF"/>"# } else { "" };
        let align = if right { r#"<w:jc w:val="right"/>"# } else { "" };
        format!(
            r#"<w:tc><w:tcPr><w:tcW w:w="{width}" w:type="dxa"/>{shade}</w:tcPr>{}</w:tc>"#,
            docx_paragraph(Some("Cellule"), align, text, bold)
        )
    };
    if !columns.is_empty() {
        // La rangée d’en-tête se répète en haut de chaque page.
        out.push_str(r#"<w:tr><w:trPr><w:tblHeader/></w:trPr>"#);
        for (index, width) in twips.iter().enumerate() {
            out.push_str(&cell(columns.get(index).map_or("", String::as_str), *width, true, false, true));
        }
        out.push_str("</w:tr>");
    }
    for row in rows {
        out.push_str("<w:tr><w:trPr><w:cantSplit/></w:trPr>");
        for (index, width) in twips.iter().enumerate() {
            let value = row.get(index).unwrap_or(&Value::Null);
            out.push_str(&cell(&cell_text(value), *width, false, value.is_number(), false));
        }
        out.push_str("</w:tr>");
    }
    out.push_str("</w:tbl>");
    // Un paragraphe vide sépare deux tableaux qui se suivent (Word les fusionnerait).
    out.push_str("<w:p/>");
    out
}

const DOCX_STYLES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:eastAsia="Calibri" w:cs="Calibri"/><w:sz w:val="22"/><w:szCs w:val="22"/><w:lang w:val="fr-FR" w:eastAsia="en-US" w:bidi="ar-SA"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="120" w:line="276" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style><w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:spacing w:after="240"/></w:pPr><w:rPr><w:b/><w:sz w:val="44"/><w:szCs w:val="44"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before="360" w:after="120"/><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:sz w:val="36"/><w:szCs w:val="36"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before="240" w:after="120"/><w:outlineLvl w:val="1"/></w:pPr><w:rPr><w:b/><w:sz w:val="29"/><w:szCs w:val="29"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading3"><w:name w:val="heading 3"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before="200" w:after="80"/><w:outlineLvl w:val="2"/></w:pPr><w:rPr><w:b/><w:sz w:val="24"/><w:szCs w:val="24"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="ListParagraph"><w:name w:val="List Paragraph"/><w:basedOn w:val="Normal"/><w:qFormat/><w:pPr><w:spacing w:after="60"/><w:ind w:left="720"/><w:contextualSpacing/></w:pPr></w:style><w:style w:type="paragraph" w:styleId="Cellule"><w:name w:val="Cellule"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:before="40" w:after="40" w:line="240" w:lineRule="auto"/></w:pPr><w:rPr><w:sz w:val="20"/><w:szCs w:val="20"/></w:rPr></w:style><w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/><w:tblPr><w:tblInd w:w="0" w:type="dxa"/><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="108" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="108" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style><w:style w:type="table" w:styleId="Tableau"><w:name w:val="Tableau"/><w:basedOn w:val="TableNormal"/><w:tblPr><w:tblBorders><w:top w:val="single" w:sz="4" w:space="0" w:color="BFBFBF"/><w:left w:val="single" w:sz="4" w:space="0" w:color="BFBFBF"/><w:bottom w:val="single" w:sz="4" w:space="0" w:color="BFBFBF"/><w:right w:val="single" w:sz="4" w:space="0" w:color="BFBFBF"/><w:insideH w:val="single" w:sz="4" w:space="0" w:color="BFBFBF"/><w:insideV w:val="single" w:sz="4" w:space="0" w:color="BFBFBF"/></w:tblBorders></w:tblPr></w:style></w:styles>"#;

fn docx_numbering(ordered_lists: usize) -> String {
    let level = |format: &str, text: &str, font: &str| {
        format!(
            r#"<w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="{format}"/><w:lvlText w:val="{text}"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr>{font}</w:lvl>"#
        )
    };
    let mut out = String::from(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#);
    out.push_str(&format!(
        r#"<w:abstractNum w:abstractNumId="0"><w:multiLevelType w:val="singleLevel"/>{}</w:abstractNum>"#,
        level("bullet", "•", r#"<w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri"/></w:rPr>"#)
    ));
    out.push_str(&format!(
        r#"<w:abstractNum w:abstractNumId="1"><w:multiLevelType w:val="singleLevel"/>{}</w:abstractNum>"#,
        level("decimal", "%1.", "")
    ));
    out.push_str(r#"<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>"#);
    // Chaque liste numérotée repart de 1 : une instance de numérotation par liste.
    for index in 0..ordered_lists {
        out.push_str(&format!(
            r#"<w:num w:numId="{}"><w:abstractNumId w:val="1"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="1"/></w:lvlOverride></w:num>"#,
            index + 2
        ));
    }
    out.push_str("</w:numbering>");
    out
}

/// Document Word (.docx) A4 : titre facultatif, puis les blocs (titres, paragraphes, listes, tableaux, sauts de page).
pub fn render_docx(title: Option<&str>, blocks: &[Block]) -> AppResult<Vec<u8>> {
    let mut body = String::new();
    if let Some(title) = title.filter(|title| !title.trim().is_empty()) {
        body.push_str(&docx_paragraph(Some("Title"), "", title, false));
    }
    let mut ordered = 0;
    for block in blocks {
        match block {
            Block::Heading { text, level } => {
                let style = format!("Heading{}", (*level).clamp(1, 3));
                body.push_str(&docx_paragraph(Some(&style), "", text, false));
            }
            Block::Paragraph { text } => body.push_str(&docx_paragraph(None, "", text, false)),
            Block::List { items, ordered: numbered } => {
                let id = if *numbered {
                    ordered += 1;
                    ordered + 1
                } else {
                    1
                };
                let numbering = format!(r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="{id}"/></w:numPr>"#);
                for item in items {
                    body.push_str(&docx_paragraph(Some("ListParagraph"), &numbering, item, false));
                }
            }
            Block::Table { columns, rows, widths } => body.push_str(&docx_table(columns, rows, widths)),
            Block::PageBreak => body.push_str(r#"<w:p><w:r><w:br w:type="page"/></w:r></w:p>"#),
        }
    }
    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body>{body}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1134" w:right="1134" w:bottom="1134" w:left="1134" w:header="567" w:footer="567" w:gutter="0"/></w:sectPr></w:body></w:document>"#
    );
    let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/><Override PartName="/docProps/app.xml" ContentType="application/vnd.openxmlformats-officedocument.extended-properties+xml"/></Types>"#;
    package(&[
        ("[Content_Types].xml".into(), content_types.into()),
        ("_rels/.rels".into(), root_rels("word/document.xml")),
        ("docProps/core.xml".into(), core_properties(title)),
        ("docProps/app.xml".into(), app_properties("Alfred")),
        ("word/_rels/document.xml.rels".into(), rels(&[("rId1", "styles", "styles.xml"), ("rId2", "numbering", "numbering.xml")])),
        ("word/document.xml".into(), document),
        ("word/styles.xml".into(), DOCX_STYLES.into()),
        ("word/numbering.xml".into(), docx_numbering(ordered)),
    ])
}

// ---------------------------------------------------------------------------------------------------------------
// PowerPoint
// ---------------------------------------------------------------------------------------------------------------

/// Une diapositive à produire.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Slide {
    #[serde(default)]
    pub title: Option<String>,
    /// Sous-titre d’une diapositive de titre, ou texte libre sous le titre.
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub bullets: Vec<String>,
    #[serde(default)]
    pub table: Option<SlideTable>,
    /// Notes de l’orateur.
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct SlideTable {
    #[serde(default)]
    pub columns: Vec<String>,
    #[serde(default)]
    pub rows: Vec<Vec<Value>>,
}

/// Format 16:9, en EMU (914 400 par pouce).
const SLIDE_WIDTH: i64 = 12_192_000;
const SLIDE_HEIGHT: i64 = 6_858_000;
const SIDE: i64 = 838_200;
const CONTENT_TOP: i64 = 1_690_688;
const CONTENT_BOTTOM: i64 = 6_356_350;

const P_NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;

const PPTX_THEME: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Alfred"><a:themeElements><a:clrScheme name="Alfred"><a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1><a:lt1><a:sysClr val="window" lastClr="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="1F2937"/></a:dk2><a:lt2><a:srgbClr val="F3F4F6"/></a:lt2><a:accent1><a:srgbClr val="2563EB"/></a:accent1><a:accent2><a:srgbClr val="0D9488"/></a:accent2><a:accent3><a:srgbClr val="D97706"/></a:accent3><a:accent4><a:srgbClr val="DC2626"/></a:accent4><a:accent5><a:srgbClr val="7C3AED"/></a:accent5><a:accent6><a:srgbClr val="4B5563"/></a:accent6><a:hlink><a:srgbClr val="2563EB"/></a:hlink><a:folHlink><a:srgbClr val="7C3AED"/></a:folHlink></a:clrScheme><a:fontScheme name="Alfred"><a:majorFont><a:latin typeface="Calibri"/><a:ea typeface=""/><a:cs typeface=""/></a:majorFont><a:minorFont><a:latin typeface="Calibri"/><a:ea typeface=""/><a:cs typeface=""/></a:minorFont></a:fontScheme><a:fmtScheme name="Alfred"><a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"><a:tint val="50000"/></a:schemeClr></a:solidFill><a:solidFill><a:schemeClr val="phClr"><a:shade val="80000"/></a:schemeClr></a:solidFill></a:fillStyleLst><a:lnStyleLst><a:ln w="6350"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln><a:ln w="12700"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln><a:ln w="19050"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln></a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"><a:tint val="95000"/></a:schemeClr></a:solidFill><a:solidFill><a:schemeClr val="phClr"><a:shade val="90000"/></a:schemeClr></a:solidFill></a:bgFillStyleLst></a:fmtScheme></a:themeElements><a:objectDefaults/><a:extraClrSchemeLst/></a:theme>"#;

fn pptx_text_style(levels: &str) -> String {
    format!("<a:lvl1pPr>{levels}</a:lvl1pPr>")
}

fn pptx_master() -> String {
    let title = pptx_text_style(r#"<a:lnSpc><a:spcPct val="90000"/></a:lnSpc><a:spcBef><a:spcPct val="0"/></a:spcBef><a:buNone/><a:defRPr sz="4000" b="1" kern="1200"><a:solidFill><a:schemeClr val="tx2"/></a:solidFill><a:latin typeface="+mj-lt"/><a:ea typeface="+mj-ea"/><a:cs typeface="+mj-cs"/></a:defRPr>"#);
    let body = r#"<a:lvl1pPr marL="285750" indent="-285750"><a:lnSpc><a:spcPct val="100000"/></a:lnSpc><a:spcBef><a:spcPts val="1000"/></a:spcBef><a:buFont typeface="Arial"/><a:buChar char="•"/><a:defRPr sz="2400" kern="1200"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="+mn-lt"/><a:ea typeface="+mn-ea"/><a:cs typeface="+mn-cs"/></a:defRPr></a:lvl1pPr><a:lvl2pPr marL="742950" indent="-285750"><a:spcBef><a:spcPts val="500"/></a:spcBef><a:buFont typeface="Arial"/><a:buChar char="–"/><a:defRPr sz="2000" kern="1200"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="+mn-lt"/></a:defRPr></a:lvl2pPr>"#;
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sldMaster {P_NS}><p:cSld><p:bg><p:bgRef idx="1001"><a:schemeClr val="bg1"/></p:bgRef></p:bg><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>{}{}</p:spTree></p:cSld><p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/><p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rId1"/><p:sldLayoutId id="2147483650" r:id="rId2"/></p:sldLayoutIdLst><p:txStyles><p:titleStyle>{title}</p:titleStyle><p:bodyStyle>{body}</p:bodyStyle><p:otherStyle><a:defPPr><a:defRPr lang="fr-FR"/></a:defPPr></p:otherStyle></p:txStyles></p:sldMaster>"#,
        pptx_placeholder(2, "Titre", "type=\"title\"", (SIDE, 365_125, SLIDE_WIDTH - 2 * SIDE, 1_325_563), ""),
        pptx_placeholder(3, "Texte", "type=\"body\" idx=\"1\"", (SIDE, CONTENT_TOP, SLIDE_WIDTH - 2 * SIDE, CONTENT_BOTTOM - CONTENT_TOP), ""),
    )
}

/// Une forme réservée (titre, corps) avec sa position ; `body` : ses paragraphes, vide pour un modèle.
fn pptx_placeholder(id: u32, name: &str, ph: &str, (x, y, cx, cy): (i64, i64, i64, i64), body: &str) -> String {
    let body = if body.is_empty() { "<a:p><a:endParaRPr lang=\"fr-FR\"/></a:p>" } else { body };
    // Titre d’une diapositive de titre : centré, collé au bas de sa zone ; sous-titre : centré, en haut.
    let (anchor, style) = if ph.contains("ctrTitle") {
        (r#" anchor="b""#, r#"<a:lvl1pPr algn="ctr"><a:defRPr sz="5400"/></a:lvl1pPr>"#)
    } else if ph.contains("subTitle") {
        ("", r#"<a:lvl1pPr marL="0" indent="0" algn="ctr"><a:buNone/><a:defRPr sz="2400"><a:solidFill><a:schemeClr val="tx2"/></a:solidFill></a:defRPr></a:lvl1pPr>"#)
    } else if ph.contains("title") {
        (r#" anchor="ctr""#, "")
    } else {
        ("", "")
    };
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="{name}"/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr><p:ph {ph}/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm></p:spPr><p:txBody><a:bodyPr{anchor}><a:normAutofit/></a:bodyPr><a:lstStyle>{style}</a:lstStyle>{body}</p:txBody></p:sp>"#
    )
}

fn pptx_layout(name: &str, kind: &str, shapes: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sldLayout {P_NS} type="{kind}" preserve="1"><p:cSld name="{name}"><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>{shapes}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>"#
    )
}

fn pptx_paragraphs(lines: &[&str], bullets: bool) -> String {
    let props = if bullets { "" } else { r#"<a:pPr marL="0" indent="0"><a:buNone/></a:pPr>"# };
    lines
        .iter()
        .map(|line| format!(r#"<a:p>{props}<a:r><a:rPr lang="fr-FR" dirty="0"/><a:t>{}</a:t></a:r></a:p>"#, esc(line)))
        .collect()
}

fn pptx_table(id: u32, table: &SlideTable, top: i64) -> String {
    let count = table.columns.len().max(table.rows.iter().map(Vec::len).max().unwrap_or(0)).max(1);
    let width = SLIDE_WIDTH - 2 * SIDE;
    let column = width / count as i64;
    let rows = table.rows.len() + usize::from(!table.columns.is_empty());
    let row_height: i64 = 370_840;
    let cell = |text: &str, bold: bool, right: bool| {
        let algn = if right { r#" algn="r""# } else { "" };
        let bold = if bold { r#" b="1""# } else { "" };
        format!(
            r#"<a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:pPr{algn}/><a:r><a:rPr lang="fr-FR" sz="1400"{bold} dirty="0"/><a:t>{}</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc>"#,
            esc(text)
        )
    };
    let mut out = format!(
        r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="{id}" name="Tableau"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp="1"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="{SIDE}" y="{top}"/><a:ext cx="{}" cy="{}"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tblPr firstRow="{}" bandRow="1"><a:tableStyleId>{{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}}</a:tableStyleId></a:tblPr><a:tblGrid>"#,
        column * count as i64,
        row_height * rows as i64,
        u8::from(!table.columns.is_empty()),
    );
    for _ in 0..count {
        out.push_str(&format!(r#"<a:gridCol w="{column}"/>"#));
    }
    out.push_str("</a:tblGrid>");
    if !table.columns.is_empty() {
        out.push_str(&format!(r#"<a:tr h="{row_height}">"#));
        for index in 0..count {
            out.push_str(&cell(table.columns.get(index).map_or("", String::as_str), true, false));
        }
        out.push_str("</a:tr>");
    }
    for row in &table.rows {
        out.push_str(&format!(r#"<a:tr h="{row_height}">"#));
        for index in 0..count {
            let value = row.get(index).unwrap_or(&Value::Null);
            out.push_str(&cell(&cell_text(value), false, value.is_number()));
        }
        out.push_str("</a:tr>");
    }
    out.push_str("</a:tbl></a:graphicData></a:graphic></p:graphicFrame>");
    out
}

fn pptx_slide(slide: &Slide, title_slide: bool) -> String {
    let mut shapes = String::new();
    let title = slide.title.as_deref().unwrap_or_default();
    if title_slide {
        shapes.push_str(&pptx_placeholder(2, "Titre", "type=\"ctrTitle\"", (1_524_000, 1_122_363, 9_144_000, 2_387_600), &pptx_paragraphs(&[title], false)));
        if let Some(text) = slide.text.as_deref().filter(|text| !text.trim().is_empty()) {
            let lines: Vec<&str> = text.lines().collect();
            shapes.push_str(&pptx_placeholder(3, "Sous-titre", "type=\"subTitle\" idx=\"1\"", (1_524_000, 3_602_038, 9_144_000, 1_655_762), &pptx_paragraphs(&lines, false)));
        }
    } else {
        shapes.push_str(&pptx_placeholder(2, "Titre", "type=\"title\"", (SIDE, 365_125, SLIDE_WIDTH - 2 * SIDE, 1_325_563), &pptx_paragraphs(&[title], false)));
        let mut body = String::new();
        if let Some(text) = slide.text.as_deref().filter(|text| !text.trim().is_empty()) {
            body.push_str(&pptx_paragraphs(&text.lines().collect::<Vec<_>>(), false));
        }
        body.push_str(&pptx_paragraphs(&slide.bullets.iter().map(String::as_str).collect::<Vec<_>>(), true));
        let lines = slide.bullets.len() + slide.text.as_deref().map_or(0, |text| text.lines().count());
        let mut top = CONTENT_TOP;
        if !body.is_empty() {
            // Avec un tableau, le texte ne prend que la hauteur de ses lignes.
            let height = if slide.table.is_some() { (lines as i64 * 480_000).clamp(480_000, 2_400_000) } else { CONTENT_BOTTOM - CONTENT_TOP };
            shapes.push_str(&pptx_placeholder(3, "Texte", "type=\"body\" idx=\"1\"", (SIDE, top, SLIDE_WIDTH - 2 * SIDE, height), &body));
            top += height + 180_000;
        }
        if let Some(table) = &slide.table {
            shapes.push_str(&pptx_table(4, table, top));
        }
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sld {P_NS}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>{shapes}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"#
    )
}

fn pptx_notes_master() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:notesMaster {P_NS}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr><p:sp><p:nvSpPr><p:cNvPr id="2" name="Image de la diapositive"/><p:cNvSpPr><a:spLocks noGrp="1" noRot="1" noChangeAspect="1"/></p:cNvSpPr><p:nvPr><p:ph type="sldImg" idx="2"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="685800" y="1143000"/><a:ext cx="5486400" cy="3086100"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/></p:spPr></p:sp><p:sp><p:nvSpPr><p:cNvPr id="3" name="Notes"/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr><p:ph type="body" sz="quarter" idx="3"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="685800" y="4400550"/><a:ext cx="5486400" cy="3600450"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:endParaRPr lang="fr-FR"/></a:p></p:txBody></p:sp></p:spTree></p:cSld><p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/><p:notesStyle><a:lvl1pPr marL="0" algn="l" defTabSz="914400" rtl="0" eaLnBrk="1" latinLnBrk="0" hangingPunct="1"><a:defRPr sz="1200" kern="1200"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="+mn-lt"/><a:ea typeface="+mn-ea"/><a:cs typeface="+mn-cs"/></a:defRPr></a:lvl1pPr></p:notesStyle></p:notesMaster>"#
    )
}

fn pptx_notes(notes: &str) -> String {
    let lines: Vec<&str> = notes.lines().collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:notes {P_NS}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr><p:sp><p:nvSpPr><p:cNvPr id="2" name="Image de la diapositive"/><p:cNvSpPr><a:spLocks noGrp="1" noRot="1" noChangeAspect="1"/></p:cNvSpPr><p:nvPr><p:ph type="sldImg"/></p:nvPr></p:nvSpPr><p:spPr/></p:sp><p:sp><p:nvSpPr><p:cNvPr id="3" name="Notes"/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr><p:ph type="body" idx="1"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/>{}</p:txBody></p:sp></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>"#,
        pptx_paragraphs(&lines, false)
    )
}

/// Présentation PowerPoint (.pptx) 16:9. La première diapositive est une diapositive de titre si `title` est donné ;
/// chaque diapositive a un titre, un texte, des puces et un tableau, chacun facultatif, et ses notes.
pub fn render_pptx(title: Option<&str>, slides: &[Slide]) -> AppResult<Vec<u8>> {
    let mut all: Vec<(&Slide, bool)> = Vec::new();
    let cover = title.filter(|title| !title.trim().is_empty()).map(|title| Slide { title: Some(title.to_string()), ..Slide::default() });
    if let Some(cover) = &cover {
        all.push((cover, true));
    }
    all.extend(slides.iter().map(|slide| (slide, false)));
    if all.is_empty() {
        return Err(AppError::new("Une présentation a au moins une diapositive."));
    }
    let has_notes = all.iter().any(|(slide, _)| slide.notes.as_deref().is_some_and(|notes| !notes.trim().is_empty()));
    let mut parts: Vec<(String, String)> = Vec::new();
    let mut types = String::from(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/><Override PartName="/ppt/slideMasters/slideMaster1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml"/><Override PartName="/ppt/slideLayouts/slideLayout1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml"/><Override PartName="/ppt/slideLayouts/slideLayout2.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml"/><Override PartName="/ppt/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/><Override PartName="/ppt/presProps.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presProps+xml"/><Override PartName="/ppt/viewProps.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.viewProps+xml"/><Override PartName="/ppt/tableStyles.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.tableStyles+xml"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/><Override PartName="/docProps/app.xml" ContentType="application/vnd.openxmlformats-officedocument.extended-properties+xml"/>"#);
    let mut slide_ids = String::new();
    // rId1 : le masque ; rId2 à 4 : propriétés, vue, styles de tableau ; rId5 : le thème ; rId6 : le masque des notes ;
    // puis les diapositives.
    let mut links: Vec<(String, String, String)> = vec![
        ("rId1".into(), "slideMaster".into(), "slideMasters/slideMaster1.xml".into()),
        ("rId2".into(), "presProps".into(), "presProps.xml".into()),
        ("rId3".into(), "viewProps".into(), "viewProps.xml".into()),
        ("rId4".into(), "tableStyles".into(), "tableStyles.xml".into()),
        ("rId5".into(), "theme".into(), "theme/theme1.xml".into()),
    ];
    if has_notes {
        links.push(("rId6".into(), "notesMaster".into(), "notesMasters/notesMaster1.xml".into()));
        types.push_str(r#"<Override PartName="/ppt/notesMasters/notesMaster1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.notesMaster+xml"/><Override PartName="/ppt/theme/theme2.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/>"#);
        parts.push(("ppt/notesMasters/notesMaster1.xml".into(), pptx_notes_master()));
        parts.push(("ppt/notesMasters/_rels/notesMaster1.xml.rels".into(), rels(&[("rId1", "theme", "../theme/theme2.xml")])));
        parts.push(("ppt/theme/theme2.xml".into(), PPTX_THEME.into()));
    }
    for (index, (slide, cover)) in all.iter().enumerate() {
        let number = index + 1;
        let id = format!("rId{}", number + 10);
        links.push((id.clone(), "slide".into(), format!("slides/slide{number}.xml")));
        slide_ids.push_str(&format!(r#"<p:sldId id="{}" r:id="{id}"/>"#, 255 + number));
        types.push_str(&format!(
            r#"<Override PartName="/ppt/slides/slide{number}.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/>"#
        ));
        parts.push((format!("ppt/slides/slide{number}.xml"), pptx_slide(slide, *cover)));
        let layout = if *cover { "../slideLayouts/slideLayout1.xml" } else { "../slideLayouts/slideLayout2.xml" };
        let notes = slide.notes.as_deref().filter(|notes| !notes.trim().is_empty());
        let mut slide_links = vec![("rId1", "slideLayout", layout)];
        let notes_target = format!("../notesSlides/notesSlide{number}.xml");
        if let Some(notes) = notes {
            slide_links.push(("rId2", "notesSlide", &notes_target));
            types.push_str(&format!(
                r#"<Override PartName="/ppt/notesSlides/notesSlide{number}.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml"/>"#
            ));
            parts.push((format!("ppt/notesSlides/notesSlide{number}.xml"), pptx_notes(notes)));
            let back = format!("../slides/slide{number}.xml");
            parts.push((
                format!("ppt/notesSlides/_rels/notesSlide{number}.xml.rels"),
                rels(&[("rId1", "notesMaster", "../notesMasters/notesMaster1.xml"), ("rId2", "slide", &back)]),
            ));
        }
        parts.push((format!("ppt/slides/_rels/slide{number}.xml.rels"), rels(&slide_links)));
    }
    types.push_str("</Types>");
    let notes_master_list = if has_notes { r#"<p:notesMasterIdLst><p:notesMasterId r:id="rId6"/></p:notesMasterIdLst>"# } else { "" };
    let presentation = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:presentation {P_NS} saveSubsetFonts="1"><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst>{notes_master_list}<p:sldIdLst>{slide_ids}</p:sldIdLst><p:sldSz cx="{SLIDE_WIDTH}" cy="{SLIDE_HEIGHT}"/><p:notesSz cx="6858000" cy="9144000"/><p:defaultTextStyle><a:defPPr><a:defRPr lang="fr-FR"/></a:defPPr></p:defaultTextStyle></p:presentation>"#
    );
    let presentation_links: Vec<(&str, &str, &str)> =
        links.iter().map(|(id, kind, target)| (id.as_str(), kind.as_str(), target.as_str())).collect();
    let title_layout = pptx_layout(
        "Diapositive de titre",
        "title",
        &format!(
            "{}{}",
            pptx_placeholder(2, "Titre", "type=\"ctrTitle\"", (1_524_000, 1_122_363, 9_144_000, 2_387_600), ""),
            pptx_placeholder(3, "Sous-titre", "type=\"subTitle\" idx=\"1\"", (1_524_000, 3_602_038, 9_144_000, 1_655_762), "")
        ),
    );
    let content_layout = pptx_layout(
        "Titre et contenu",
        "obj",
        &format!(
            "{}{}",
            pptx_placeholder(2, "Titre", "type=\"title\"", (SIDE, 365_125, SLIDE_WIDTH - 2 * SIDE, 1_325_563), ""),
            pptx_placeholder(3, "Texte", "idx=\"1\"", (SIDE, CONTENT_TOP, SLIDE_WIDTH - 2 * SIDE, CONTENT_BOTTOM - CONTENT_TOP), "")
        ),
    );
    parts.splice(
        0..0,
        [
            ("[Content_Types].xml".to_string(), types),
            ("_rels/.rels".into(), root_rels("ppt/presentation.xml")),
            ("docProps/core.xml".into(), core_properties(title)),
            ("docProps/app.xml".into(), app_properties("Alfred")),
            ("ppt/presentation.xml".into(), presentation),
            ("ppt/_rels/presentation.xml.rels".into(), rels(&presentation_links)),
            (
                "ppt/presProps.xml".into(),
                format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:presentationPr {P_NS}/>"#),
            ),
            (
                "ppt/viewProps.xml".into(),
                format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:viewPr {P_NS}><p:normalViewPr><p:restoredLeft sz="15620"/><p:restoredTop sz="94660"/></p:normalViewPr><p:gridSpacing cx="72008" cy="72008"/></p:viewPr>"#),
            ),
            (
                "ppt/tableStyles.xml".into(),
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<a:tblStyleLst xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" def="{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}"/>"#
                    .into(),
            ),
            ("ppt/theme/theme1.xml".into(), PPTX_THEME.into()),
            ("ppt/slideMasters/slideMaster1.xml".into(), pptx_master()),
            (
                "ppt/slideMasters/_rels/slideMaster1.xml.rels".into(),
                rels(&[
                    ("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml"),
                    ("rId2", "slideLayout", "../slideLayouts/slideLayout2.xml"),
                    ("rId3", "theme", "../theme/theme1.xml"),
                ]),
            ),
            ("ppt/slideLayouts/slideLayout1.xml".into(), title_layout),
            ("ppt/slideLayouts/_rels/slideLayout1.xml.rels".into(), rels(&[("rId1", "slideMaster", "../slideMasters/slideMaster1.xml")])),
            ("ppt/slideLayouts/slideLayout2.xml".into(), content_layout),
            ("ppt/slideLayouts/_rels/slideLayout2.xml.rels".into(), rels(&[("rId1", "slideMaster", "../slideMasters/slideMaster1.xml")])),
        ],
    );
    package(&parts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn blocks(value: Value) -> Vec<Block> {
        serde_json::from_value(value).unwrap()
    }

    fn read_part(bytes: &[u8], name: &str) -> String {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        part(&mut archive, name).unwrap_or_else(|| panic!("{name} absent"))
    }

    #[test]
    fn a_word_document_is_written_and_read_back() {
        let docx = render_docx(
            Some("Rapport d’activité"),
            &blocks(json!([
                { "type": "heading", "text": "Résumé & suite", "level": 2 },
                { "type": "paragraph", "text": "Été 2026 : « 42 » demandes.\nDeuxième ligne." },
                { "type": "list", "items": ["Première", "Deuxième"], "ordered": true },
                { "type": "list", "items": ["Puce"] },
                { "type": "list", "items": ["Encore un"], "ordered": true },
                { "type": "table", "columns": ["Libellé", "Nombre"], "rows": [["Pommes <rouges>", 12], ["Poires", null]], "widths": [3, 1] },
                { "type": "pageBreak" },
                { "type": "paragraph", "text": "Fin." }
            ])),
        )
        .unwrap();
        // Chaque partie est du XML bien formé.
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(docx.as_slice())).unwrap();
        for index in 0..archive.len() {
            let name = archive.by_index(index).unwrap().name().to_string();
            let xml = part(&mut archive, &name).unwrap();
            let mut reader = quick_xml::Reader::from_str(&xml);
            loop {
                match reader.read_event() {
                    Ok(Event::Eof) => break,
                    Ok(_) => {}
                    Err(error) => panic!("{name} : {error}"),
                }
            }
        }
        let text = crate::documents::docx_text(&docx).unwrap();
        for expected in ["Rapport d’activité", "Résumé & suite", "« 42 »", "Deuxième ligne", "Pommes <rouges>", "12", "Fin."] {
            assert!(text.contains(expected), "« {expected} » absent de :\n{text}");
        }
        // Deux listes numérotées, chacune repart de 1.
        let numbering = read_part(&docx, "word/numbering.xml");
        assert!(numbering.contains(r#"w:numId="2""#) && numbering.contains(r#"w:numId="3""#));
        assert!(read_part(&docx, "word/document.xml").contains("<w:tblHeader/>"));
    }

    #[test]
    fn a_presentation_is_written_and_read_back_in_order() {
        let slides: Vec<Slide> = serde_json::from_value(json!([
            { "title": "Objectifs", "bullets": ["Réduire les délais", "Clients & partenaires"], "notes": "Parler lentement." },
            { "title": "Chiffres", "text": "Bilan 2026", "table": { "columns": ["Mois", "Total"], "rows": [["Janvier", 1200], ["Février", 980.5]] } },
            { "title": "Merci" }
        ]))
        .unwrap();
        let pptx = render_pptx(Some("Revue trimestrielle"), &slides).unwrap();
        let read = pptx_slides(&pptx).unwrap();
        assert_eq!(read.len(), 4);
        assert_eq!(read[0], "Revue trimestrielle");
        assert_eq!(read[1], "Objectifs\nRéduire les délais\nClients & partenaires\n\nNotes : Parler lentement.");
        assert_eq!(read[2], "Chiffres\nBilan 2026\nMois\tTotal\nJanvier\t1200\nFévrier\t980.5");
        assert_eq!(read[3], "Merci");
        assert!(read_part(&pptx, "[Content_Types].xml").contains("notesSlide2.xml"));
        assert!(render_pptx(None, &[]).is_err());
    }

    #[test]
    fn slides_are_read_in_the_order_of_the_presentation() {
        // La diapositive 2 du fichier vient en premier dans la présentation.
        let mut buffer = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buffer);
            let options = zip::write::SimpleFileOptions::default();
            let mut add = |name: &str, content: &str| {
                zip.start_file(name, options).unwrap();
                zip.write_all(content.as_bytes()).unwrap();
            };
            add("ppt/presentation.xml", r#"<p:presentation xmlns:p="p" xmlns:r="r"><p:sldIdLst><p:sldId id="1" r:id="rB"/><p:sldId id="2" r:id="rA"/></p:sldIdLst></p:presentation>"#);
            add("ppt/_rels/presentation.xml.rels", r#"<Relationships><Relationship Id="rA" Type="x/slide" Target="slides/slide1.xml"/><Relationship Id="rB" Type="x/slide" Target="/ppt/slides/slide2.xml"/></Relationships>"#);
            add("ppt/slides/slide1.xml", r#"<p:sld xmlns:p="p" xmlns:a="a"><a:p><a:r><a:t>Un</a:t></a:r><a:fld type="slidenum"><a:t>9</a:t></a:fld></a:p></p:sld>"#);
            add("ppt/slides/slide2.xml", r#"<p:sld xmlns:p="p" xmlns:a="a"><a:p><a:r><a:t>D&#233;but</a:t></a:r><a:br/><a:r><a:t>suite</a:t></a:r></a:p></p:sld>"#);
            zip.finish().unwrap();
        }
        assert_eq!(pptx_slides(buffer.get_ref()).unwrap(), vec!["Début\nsuite".to_string(), "Un".to_string()]);
        assert!(pptx_slides(b"pas un zip").is_err());
    }

    #[test]
    fn a_workbook_is_read_sheet_by_sheet() {
        let sheets: Vec<crate::documents::Sheet> = serde_json::from_value(json!([
            { "name": "Ventes", "columns": ["Mois", "Total", "Payé"], "rows": [["Janvier", 1200, true], ["Février\tbis", 980.5, false]] },
            { "name": "Vide", "rows": [] }
        ]))
        .unwrap();
        let bytes = crate::documents::render_xlsx(&sheets).unwrap();
        let read = spreadsheet_sheets(&bytes).unwrap();
        assert_eq!(read.len(), 2);
        assert_eq!(read[0].name, "Ventes");
        assert_eq!(read[0].text, "Mois\tTotal\tPayé\nJanvier\t1200\tVRAI\nFévrier bis\t980.5\tFAUX");
        assert_eq!(read[1].text, "");
        assert!(spreadsheet_sheets(b"pas un classeur").is_err());
    }

    #[test]
    fn a_date_cell_reads_as_a_french_date() {
        use rust_xlsxwriter::{ExcelDateTime, Format, Workbook};
        let mut workbook = Workbook::new();
        let sheet = workbook.add_worksheet();
        let format = Format::new().set_num_format("dd/mm/yyyy");
        sheet.write_datetime_with_format(0, 0, ExcelDateTime::from_ymd(2026, 12, 8).unwrap(), &format).unwrap();
        let bytes = workbook.save_to_buffer().unwrap();
        assert_eq!(spreadsheet_sheets(&bytes).unwrap()[0].text, "08/12/2026");
    }
}

