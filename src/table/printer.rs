use super::{row::Row, style::Style};
use csv::{Reader, ReaderBuilder, StringRecord};
use std::io::{self, Result, Write};
use unicode_width::UnicodeWidthStr;

pub struct TablePrinter {
    header: Option<StringRecord>,
    widths: Vec<usize>,
    records: Box<dyn Iterator<Item = csv::Result<StringRecord>>>,
    with_seq: bool,
}

impl TablePrinter {
    pub(crate) fn new<R: 'static + io::Read>(mut rdr: Reader<R>, sniff_rows: usize, with_seq: bool) -> Result<Self> {
        let header = rdr.has_headers().then(|| rdr.headers()).transpose()?.cloned();
        let mut buf = Vec::new();
        let widths = sniff_widths(&mut rdr, header.as_ref(), sniff_rows, with_seq, |record| {
            buf.push(record.clone())
        })?;
        let records = Box::new(buf.into_iter().map(Ok).chain(rdr.into_records()));
        Ok(Self { header, widths, records, with_seq })
    }

    pub(crate) fn new_two_pass<R: 'static + io::Read + io::Seek>(
        reader: &ReaderBuilder,
        input: R,
        with_seq: bool,
    ) -> Result<Self> {
        let mut rdr = reader.from_reader(input);
        let header = rdr.has_headers().then(|| rdr.headers()).transpose()?.cloned();
        let widths = sniff_widths(&mut rdr, header.as_ref(), usize::MAX, with_seq, |_| {})?;

        // Restart with the same CSV settings so header and BOM handling match the first pass.
        let mut input = rdr.into_inner();
        input.rewind()?;
        let records = Box::new(reader.from_reader(input).into_records());
        Ok(Self { header, widths, records, with_seq })
    }

    pub(crate) fn writeln<W: Write>(self, wtr: &mut W, fmt: &Style) -> Result<()> {
        let widths = &self.widths;
        fmt.rowseps
            .top
            .map(|sep| fmt.write_row_sep(wtr, widths, &sep))
            .transpose()?;

        let mut iter = self.records.peekable();

        if let Some(header) = self.header {
            let row: Row = self.with_seq.then_some("#").into_iter().chain(header.iter()).collect();
            row.writeln(wtr, fmt, widths, fmt.header_align)?;
            if iter.peek().is_some() {
                fmt.rowseps
                    .snd
                    .map(|sep| fmt.write_row_sep(wtr, widths, &sep))
                    .transpose()?;
            }
        }

        let mut seq = 1;
        while let Some(record) = iter.next().transpose()? {
            let seq_str = self.with_seq.then(|| seq.to_string());
            let row: Row = seq_str.iter().map(|s| s.as_str()).chain(record.into_iter()).collect();
            row.writeln(wtr, fmt, widths, fmt.body_align)?;
            if let Some(mid) = &fmt.rowseps.mid
                && iter.peek().is_some()
            {
                fmt.write_row_sep(wtr, widths, mid)?;
            }
            seq += 1;
        }

        fmt.rowseps
            .bot
            .map(|sep| fmt.write_row_sep(wtr, widths, &sep))
            .transpose()?;

        wtr.flush()
    }
}

fn sniff_widths<R: io::Read>(
    rdr: &mut Reader<R>,
    header: Option<&StringRecord>,
    sniff_rows: usize,
    with_seq: bool,
    mut on_record: impl FnMut(&StringRecord),
) -> Result<Vec<usize>> {
    let mut widths = Vec::new();

    fn update_widths(record: &StringRecord, widths: &mut Vec<usize>) {
        widths.resize(record.len(), 0);
        record
            .into_iter()
            .map(UnicodeWidthStr::width_cjk)
            .enumerate()
            .for_each(|(i, width)| widths[i] = widths[i].max(width))
    }

    let mut record = header.cloned().unwrap_or_default();
    update_widths(&record, &mut widths);

    let mut seq = 1;
    while seq <= sniff_rows && rdr.read_record(&mut record)? {
        update_widths(&record, &mut widths);
        seq += 1;
        on_record(&record);
    }

    if with_seq {
        widths.insert(0, seq.to_string().width());
    }
    Ok(widths)
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::table::{RowSep, StyleBuilder};
    use anyhow::Result;
    use csv::ReaderBuilder;

    macro_rules! gen_table {
        ($($line:expr)*) => {
            concat!(
                $($line, "\n",)*
            )
        };
    }

    #[test]
    fn test_write() -> Result<()> {
        let text = "a,b,c\n1,2,3\n4,5,6";
        let rdr = ReaderBuilder::new().has_headers(true).from_reader(text.as_bytes());
        let wtr = TablePrinter::new(rdr, 3, false)?;

        let mut buf = Vec::new();
        wtr.writeln(&mut buf, &Style::default())?;

        assert_eq!(
            gen_table!(
                "+---+---+---+"
                "| a | b | c |"
                "+---+---+---+"
                "| 1 | 2 | 3 |"
                "+---+---+---+"
                "| 4 | 5 | 6 |"
                "+---+---+---+"
            ),
            std::str::from_utf8(&buf)?
        );
        Ok(())
    }

    #[test]
    fn test_write_without_padding() -> Result<()> {
        let text = "a,b,c\n1,2,3\n4,5,6";
        let rdr = ReaderBuilder::new().has_headers(true).from_reader(text.as_bytes());
        let wtr = TablePrinter::new(rdr, 3, false)?;
        let fmt = StyleBuilder::default().padding(0).build();

        let mut buf = Vec::new();
        wtr.writeln(&mut buf, &fmt)?;

        assert_eq!(
            gen_table!(
                "+-+-+-+"
                "|a|b|c|"
                "+-+-+-+"
                "|1|2|3|"
                "+-+-+-+"
                "|4|5|6|"
                "+-+-+-+"
            ),
            std::str::from_utf8(&buf)?
        );
        Ok(())
    }

    #[test]
    fn test_write_with_indent() -> Result<()> {
        let text = "a,b,c\n1,2,3\n4,5,6";
        let rdr = ReaderBuilder::new().has_headers(true).from_reader(text.as_bytes());
        let wtr = TablePrinter::new(rdr, 3, false)?;
        let fmt = StyleBuilder::default().indent(4).build();

        let mut buf = Vec::new();
        wtr.writeln(&mut buf, &fmt)?;

        assert_eq!(
            gen_table!(
                "    +---+---+---+"
                "    | a | b | c |"
                "    +---+---+---+"
                "    | 1 | 2 | 3 |"
                "    +---+---+---+"
                "    | 4 | 5 | 6 |"
                "    +---+---+---+"
            ),
            std::str::from_utf8(&buf)?
        );
        Ok(())
    }

    #[test]
    fn test_only_header() -> Result<()> {
        let text = "a,ab,abc";
        let rdr = ReaderBuilder::new().has_headers(true).from_reader(text.as_bytes());
        let wtr = TablePrinter::new(rdr, 3, false)?;
        let fmt = Style::default();

        let mut buf = Vec::new();
        wtr.writeln(&mut buf, &fmt)?;

        assert_eq!(
            gen_table!(
                "+---+----+-----+"
                "| a | ab | abc |"
                "+---+----+-----+"
            ),
            std::str::from_utf8(&buf)?
        );
        Ok(())
    }

    #[test]
    fn test_without_header() -> Result<()> {
        let text = "1,123,35\n383,2, 17";
        let rdr = ReaderBuilder::new().has_headers(false).from_reader(text.as_bytes());
        let wtr = TablePrinter::new(rdr, 3, false)?;
        let fmt = StyleBuilder::new()
            .col_sep('│')
            .row_seps(
                RowSep::new('─', '╭', '┬', '╮'),
                RowSep::new('─', '├', '┼', '┤'),
                None,
                RowSep::new('─', '╰', '┴', '╯'),
            )
            .build();

        let mut buf = Vec::new();
        wtr.writeln(&mut buf, &fmt)?;

        assert_eq!(
            gen_table!(
                "╭─────┬─────┬─────╮"
                "│ 1   │ 123 │ 35  │"
                "│ 383 │ 2   │  17 │"
                "╰─────┴─────┴─────╯"
            ),
            std::str::from_utf8(&buf)?
        );
        Ok(())
    }

    #[test]
    fn test_with_seq() -> Result<()> {
        let text = "a,b,c\n1,2,3\n4,5,6";
        let rdr = ReaderBuilder::new().has_headers(true).from_reader(text.as_bytes());
        let wtr = TablePrinter::new(rdr, 3, true)?;

        let mut buf = Vec::new();
        wtr.writeln(&mut buf, &Style::default())?;

        assert_eq!(
            gen_table!(
                "+---+---+---+---+"
                "| # | a | b | c |"
                "+---+---+---+---+"
                "| 1 | 1 | 2 | 3 |"
                "+---+---+---+---+"
                "| 2 | 4 | 5 | 6 |"
                "+---+---+---+---+"
            ),
            std::str::from_utf8(&buf)?
        );
        Ok(())
    }

    #[test]
    fn test_two_pass_preserves_tail_widths_and_csv_settings() -> Result<()> {
        let text = "\u{feff}id;name\r\n1;a\r\n1234561;\"b;c\"\r\n";
        for has_headers in [true, false] {
            let mut reader = ReaderBuilder::new();
            reader.has_headers(has_headers).delimiter(b';');
            let expected = TablePrinter::new(reader.from_reader(text.as_bytes()), usize::MAX, true)?;
            let actual = TablePrinter::new_two_pass(&reader, io::Cursor::new(text.as_bytes()), true)?;
            let mut expected_output = Vec::new();
            let mut actual_output = Vec::new();
            expected.writeln(&mut expected_output, &Style::default())?;
            actual.writeln(&mut actual_output, &Style::default())?;
            assert_eq!(actual_output, expected_output);
            assert!(std::str::from_utf8(&actual_output)?.contains("1234561"));
        }
        Ok(())
    }
}
