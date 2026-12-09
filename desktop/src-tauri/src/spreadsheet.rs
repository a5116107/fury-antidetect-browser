// SPDX-License-Identifier: AGPL-3.0-or-later
//! Passive local XLSX values only. No paths, extraction, formulas or external IO.
use base64::Engine;
use calamine::{Data, Reader, Xlsx};
use quick_xml::events::Event;
use serde::Serialize;
use std::collections::HashSet;
use std::io::{Cursor, Read};

const INPUT_LIMIT: usize = 4 * 1024 * 1024;
const EXPANDED_LIMIT: u64 = 32 * 1024 * 1024;
const ROWS: usize = 10_000;
const COLS: usize = 64;
const CELLS: usize = 100_000;
static PARSING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Serialize)]
pub struct Sheet {
    name: String,
    rows: Vec<Vec<String>>,
}

fn coordinate(value: &[u8]) -> Result<(usize, usize)> {
    let mut split = 0;
    let mut column = 0usize;
    while let Some(ch @ b'A'..=b'Z') = value.get(split) {
        column = column
            .checked_mul(26)
            .and_then(|n| n.checked_add((ch - b'A' + 1) as usize))
            .ok_or("csv.workbookLimit")?;
        split += 1;
    }
    let row = std::str::from_utf8(&value[split..])
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .ok_or("csv.workbookInvalid")?;
    if column == 0 || row == 0 {
        return Err("csv.workbookInvalid");
    }
    if column > COLS || row > ROWS || column.saturating_mul(row) > CELLS {
        return Err("csv.workbookLimit");
    }
    Ok((row, column))
}

fn xml_bounds(bytes: &[u8]) -> Result<()> {
    let mut reader = quick_xml::Reader::from_reader(bytes);
    let mut cells = 0;
    let mut rows = 0;
    let mut row_cells = 0;
    let mut max_row = 0;
    let mut max_col = 0;
    loop {
        match reader.read_event().map_err(|_| "csv.workbookInvalid")? {
            Event::Eof => break,
            Event::DocType(_) => return Err("csv.workbookInvalid"),
            Event::Start(tag) | Event::Empty(tag) => {
                let name = tag.local_name();
                if name.as_ref() == "Relationship" {
                    let mut kind = String::new();
                    let mut target = String::new();
                    for attr in tag.attributes() {
                        let attr = attr.map_err(|_| "csv.workbookInvalid")?;
                        match attr.key.as_ref() {
                            "Type" => kind = attr.value.to_string(),
                            "Target" => target = attr.value.to_string(),
                            "TargetMode" if attr.value.eq_ignore_ascii_case("external") => {
                                return Err("csv.workbookInvalid")
                            }
                            _ => {}
                        }
                    }
                    if kind.ends_with("/officeDocument")
                        && target != "xl/workbook.xml"
                        && target != "/xl/workbook.xml"
                    {
                        return Err("csv.workbookInvalid");
                    }
                    if kind.ends_with("/worksheet")
                        && (!(target.starts_with("worksheets/")
                            || target.starts_with("/xl/worksheets/"))
                            || !target.ends_with(".xml")
                            || target.contains(".."))
                    {
                        return Err("csv.workbookInvalid");
                    }
                }
                if name.as_ref() == "f" {
                    return Err("csv.workbookFormula");
                }
                match name.as_ref() {
                    "row" => {
                        rows += 1;
                        row_cells = 0;
                        if rows > ROWS {
                            return Err("csv.workbookLimit");
                        }
                    }
                    "c" => {
                        cells += 1;
                        row_cells += 1;
                        if cells > CELLS || row_cells > COLS {
                            return Err("csv.workbookLimit");
                        }
                    }
                    _ => {}
                }
                for attr in tag.attributes() {
                    let attr = attr.map_err(|_| "csv.workbookInvalid")?;
                    if name.as_ref() == "row" && attr.key.as_ref() == "r" {
                        let row = attr
                            .value
                            .parse::<usize>()
                            .ok()
                            .ok_or("csv.workbookInvalid")?;
                        if row == 0 || row > ROWS {
                            return Err("csv.workbookLimit");
                        }
                        max_row = max_row.max(row);
                    }
                    if (name.as_ref() == "c" && attr.key.as_ref() == "r")
                        || (name.as_ref() == "dimension" && attr.key.as_ref() == "ref")
                    {
                        for part in attr.value.split(':') {
                            let (row, col) = coordinate(part.as_bytes())?;
                            max_row = max_row.max(row);
                            max_col = max_col.max(col);
                        }
                    }
                }
                if max_row.saturating_mul(max_col) > CELLS {
                    return Err("csv.workbookLimit");
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn preflight(bytes: &[u8]) -> Result<()> {
    let mut archive =
        zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| "csv.workbookInvalid")?;
    if archive.has_duplicate_names() {
        return Err("csv.workbookInvalid");
    }
    if archive.len() > 256 {
        return Err("csv.workbookLimit");
    }
    let mut names = HashSet::new();
    let mut expanded = 0u64;
    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(|_| "csv.workbookInvalid")?;
        let name = entry
            .name()
            .map_err(|_| "csv.workbookInvalid")?
            .into_owned();
        if !names.insert(name.clone())
            || name.contains('\\')
            || name.split('/').any(|part| part == "..")
        {
            return Err("csv.workbookInvalid");
        }
        if name.ends_with("vbaProject.bin") || name.starts_with("xl/externalLinks/") {
            return Err("csv.workbookInvalid");
        }
        expanded = expanded
            .checked_add(entry.size())
            .ok_or("csv.workbookLimit")?;
        if expanded > EXPANDED_LIMIT {
            return Err("csv.workbookLimit");
        }
        let declared = entry.size();
        let mut body = Vec::new();
        entry
            .take(EXPANDED_LIMIT + 1)
            .read_to_end(&mut body)
            .map_err(|_| "csv.workbookInvalid")?;
        if body.len() as u64 != declared {
            return Err("csv.workbookInvalid");
        }
        if name.to_ascii_lowercase().ends_with(".xml") || name.ends_with(".rels") {
            xml_bounds(&body)?;
        }
    }
    if !names.contains("xl/workbook.xml") || !names.contains("[Content_Types].xml") {
        return Err("csv.workbookInvalid");
    }
    Ok(())
}

pub fn parse(encoded: &str) -> Result<Vec<Sheet>> {
    if encoded.len() > INPUT_LIMIT.div_ceil(3) * 4 {
        return Err("csv.workbookLimit");
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|_| "csv.workbookInvalid")?;
    if bytes.len() > INPUT_LIMIT {
        return Err("csv.workbookLimit");
    }
    preflight(&bytes)?;
    let mut workbook = Xlsx::new(Cursor::new(bytes)).map_err(|_| "csv.workbookInvalid")?;
    let names = workbook.sheet_names().to_owned();
    if names.len() > 20 {
        return Err("csv.workbookLimit");
    }
    let mut output_bytes = 0usize;
    let mut sheets = Vec::new();
    for name in names {
        if !workbook.sheets_metadata().iter().any(|sheet| {
            sheet.name == name
                && sheet.visible == calamine::SheetVisible::Visible
                && sheet.typ == calamine::SheetType::WorkSheet
        }) {
            continue;
        }
        if name.len() > 256 || name.chars().any(char::is_control) {
            return Err("csv.workbookInvalid");
        }
        let range = workbook
            .worksheet_range(&name)
            .map_err(|_| "csv.workbookInvalid")?;
        let (height, width) = range.get_size();
        if height > ROWS || width > COLS || height.saturating_mul(width) > CELLS {
            return Err("csv.workbookLimit");
        }
        let mut rows = Vec::new();
        for row in range.rows() {
            let mut values = Vec::new();
            for value in row {
                if matches!(value, Data::Error(_)) {
                    return Err("csv.workbookInvalid");
                }
                let text = value.to_string();
                output_bytes = output_bytes
                    .checked_add(text.len() + 4)
                    .ok_or("csv.workbookLimit")?;
                if output_bytes > INPUT_LIMIT {
                    return Err("csv.workbookLimit");
                }
                values.push(text);
            }
            if values.iter().any(|v| !v.trim().is_empty()) {
                rows.push(values);
            }
        }
        sheets.push(Sheet { name, rows });
    }
    Ok(sheets)
}

#[tauri::command]
pub async fn parse_profile_workbook(
    encoded: String,
) -> std::result::Result<Vec<Sheet>, crate::commands::ApiErr> {
    if encoded.len() > INPUT_LIMIT.div_ceil(3) * 4 {
        return Err(crate::commands::ApiErr::coded(
            "csv.workbookLimit",
            "csv.workbookLimit",
        ));
    }
    let permit = PARSING
        .try_acquire()
        .map_err(|_| crate::commands::ApiErr::coded("csv.workbookBusy", "csv.workbookBusy"))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        parse(&encoded)
    })
    .await
    .map_err(|_| crate::commands::ApiErr::coded("csv.workbookInvalid", "csv.workbookInvalid"))?
    .map_err(|code| crate::commands::ApiErr::coded(code, code))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn encoded(parts: &[(&str, &str)]) -> String {
        use std::io::Write;
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, body) in parts {
            archive
                .start_file(
                    *name,
                    zip::write::SimpleFileOptions::default()
                        .compression_method(zip::CompressionMethod::Deflated),
                )
                .unwrap();
            archive.write_all(body.as_bytes()).unwrap();
        }
        base64::engine::general_purpose::STANDARD.encode(archive.finish().unwrap().into_inner())
    }
    fn workbook(worksheet: &str) -> String {
        encoded(&[
            (
                "_rels/.rels",
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
            ),
            (
                "[Content_Types].xml",
                r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/></Types>"#,
            ),
            (
                "xl/workbook.xml",
                r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Local sheet" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
            ),
            ("xl/worksheets/sheet1.xml", worksheet),
        ])
    }
    #[test]
    fn values_empty_cells_unicode_and_empty_sheet_keep_their_columns() {
        let sheets=parse(&workbook(r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>name</t></is></c><c r="B1" t="inlineStr"><is><t>notes</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>环境甲</t></is></c><c r="C2"><v>23</v></c><c r="D2" t="b"><v>1</v></c></row></sheetData></worksheet>"#)).unwrap();
        assert_eq!(sheets.len(), 1);
        assert_eq!(sheets[0].name, "Local sheet");
        assert_eq!(
            sheets[0].rows,
            vec![
                vec!["name", "notes", "", ""],
                vec!["环境甲", "", "23", "true"]
            ]
        );
        let empty=parse(&workbook(r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData/></worksheet>"#)).unwrap();
        assert!(empty[0].rows.is_empty());
    }
    #[test]
    fn declared_and_actual_expansion_limits_are_checked_before_workbook_decode() {
        let expanded = "x".repeat(EXPANDED_LIMIT as usize + 1);
        let compressed = encoded(&[("padding.txt", &expanded)]);
        assert!(compressed.len() < INPUT_LIMIT);
        assert_eq!(parse(&compressed).err(), Some("csv.workbookLimit"));
        let mut data = Vec::new();
        for i in 0..257 {
            data.push((format!("entry-{i}"), ""));
        }
        let entries = data
            .iter()
            .map(|(name, body)| (name.as_str(), *body))
            .collect::<Vec<_>>();
        assert_eq!(parse(&encoded(&entries)).err(), Some("csv.workbookLimit"));
    }
    #[tokio::test]
    async fn parser_concurrency_is_rejected_not_queued_with_file_contents() {
        let held = PARSING.acquire().await.unwrap();
        let error = parse_profile_workbook(String::new()).await.err().unwrap();
        assert_eq!(
            serde_json::to_value(error).unwrap()["code"],
            "csv.workbookBusy"
        );
        drop(held);
        let error = parse_profile_workbook("PRIVATE_FILE_DATA".into())
            .await
            .err()
            .unwrap();
        let value = serde_json::to_value(error).unwrap();
        assert_eq!(value["code"], "csv.workbookInvalid");
        assert!(!value.to_string().contains("PRIVATE"));
    }
    #[test]
    fn alternate_parts_external_relationships_and_sparse_cells_are_not_imported() {
        assert_eq!(xml_bounds(br#"<Relationships><Relationship Type="x/officeDocument" Target="other/workbook.xml"/></Relationships>"#),Err("csv.workbookInvalid"));
        assert_eq!(xml_bounds(br#"<Relationships><Relationship TargetMode="External" Target="https://PRIVATE_ENDPOINT"/></Relationships>"#),Err("csv.workbookInvalid"));
        assert_eq!(xml_bounds(br#"<worksheet><sheetData><row><c r="A1"/><c r="BL10000"/></row></sheetData></worksheet>"#),Err("csv.workbookLimit"));
        assert_eq!(xml_bounds(br#"<worksheet><sheetData><row><c r="A1"><f>PRIVATE_FORMULA</f></c></row></sheetData></worksheet>"#),Err("csv.workbookFormula"));
    }
    #[test]
    fn limits_precede_sparse_allocations_and_errors_never_echo_cells() {
        for value in [
            b"XFD1048576".as_slice(),
            b"A10001",
            b"BM1",
            b"ZZZZZZZZZZZZZZZZZZ999999999999999999999",
        ] {
            assert!(coordinate(value).is_err());
        }
        for body in [
            "<worksheet><dimension ref=\"A1:XFD1048576\"/></worksheet>",
            "<worksheet><row r=\"10001\"/></worksheet>",
        ] {
            assert_eq!(xml_bounds(body.as_bytes()), Err("csv.workbookLimit"));
        }
        assert_eq!(
            xml_bounds(b"<worksheet><row><c r=\"A1\"><f>SECRET_FORMULA</f></c></row></worksheet>"),
            Err("csv.workbookFormula")
        );
        assert_eq!(
            xml_bounds(b"<!DOCTYPE SECRET_SYSTEM><worksheet/>"),
            Err("csv.workbookInvalid")
        );
        assert_eq!(
            parse("PRIVATE_INVALID_FILE").err(),
            Some("csv.workbookInvalid")
        );
        assert_eq!(
            parse(&"A".repeat(INPUT_LIMIT.div_ceil(3) * 4 + 1)).err(),
            Some("csv.workbookLimit")
        );
        let duplicate = encoded(&[
            ("[Content_Types].xml", "<Types/>"),
            ("xl/workbook.xml", "<workbook/>"),
            ("xl/duplbook.xml", "<SECRET/>"),
        ]);
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(duplicate)
            .unwrap();
        let altered = decoded
            .windows(b"xl/duplbook.xml".len())
            .enumerate()
            .filter_map(|(at, part)| (part == b"xl/duplbook.xml").then_some(at))
            .collect::<Vec<_>>();
        let mut decoded = decoded;
        for at in altered {
            decoded[at..at + 15].copy_from_slice(b"xl/workbook.xml");
        }
        assert_eq!(preflight(&decoded), Err("csv.workbookInvalid"));
        assert_eq!(
            parse(&encoded(&[("xl/vbaProject.bin", "SECRET_MACRO")])).err(),
            Some("csv.workbookInvalid")
        );
    }
}
