//! Comics in one file: a ZIP of pictures. Reads what others made, and writes the plainest kind.

use anyhow::{Context as _, Result, bail, ensure};
use flate2::{Crc, read::DeflateDecoder};
use std::{
    fs::File,
    io::{BufWriter, Read, Seek, SeekFrom, Write},
    path::Path,
};

/// More than any page, and less than what would fill the memory of a phone.
const MOST: u64 = 128 << 20;
/// What a list of files may weigh.
const LIST: u64 = 32 << 20;

/// A file in the archive.
#[derive(Clone, Debug)]
pub struct Piece {
    pub name: String,
    packed: bool,
    size: u64,
    at: u64,
}

pub struct Reader {
    file: File,
    pub pieces: Vec<Piece>,
}

fn small(from: &[u8], at: usize) -> Result<u64> {
    Ok(u16::from_le_bytes(from.get(at..at + 2).context("The archive is damaged.")?.try_into()?).into())
}

fn large(from: &[u8], at: usize) -> Result<u64> {
    Ok(u32::from_le_bytes(from.get(at..at + 4).context("The archive is damaged.")?.try_into()?).into())
}

impl Reader {
    pub fn open(path: &Path) -> Result<Self> {
        let mut file = File::open(path).with_context(|| format!("{} could not be opened.", path.display()))?;
        let length = file.metadata()?.len();
        // The list of what is in it is at the end, before a comment of any length up to this.
        let tail = length.min(22 + 0xffff);
        file.seek(SeekFrom::Start(length - tail))?;
        let mut end = Vec::new();
        (&mut file).take(tail).read_to_end(&mut end)?;
        let at = end.windows(4).rposition(|four| four == b"PK\x05\x06").context("This is not a ZIP archive.")?;
        let (size, start) = (large(&end, at + 12)?, large(&end, at + 16)?);
        ensure!(start != 0xffff_ffff, "This archive is too large to read.");
        ensure!(size <= LIST && start + size <= length, "The archive is damaged.");
        file.seek(SeekFrom::Start(start))?;
        let mut list = vec![0; size as usize];
        file.read_exact(&mut list)?;
        let mut pieces = Vec::new();
        let mut rest = &list[..];
        while rest.starts_with(b"PK\x01\x02") {
            let name = small(rest, 28)? as usize;
            let next = 46 + name + small(rest, 30)? as usize + small(rest, 32)? as usize;
            let text = rest.get(46..46 + name).context("The archive is damaged.")?;
            let packed = match small(rest, 10)? {
                0 => false,
                8 => true,
                _ => bail!("This archive is packed in a way Komado cannot read."),
            };
            pieces.push(Piece {
                name: String::from_utf8_lossy(text).into_owned(),
                packed,
                size: large(rest, 20)?,
                at: large(rest, 42)?,
            });
            rest = rest.get(next..).context("The archive is damaged.")?;
        }
        Ok(Self { file, pieces })
    }

    pub fn read(&mut self, piece: &Piece) -> Result<Vec<u8>> {
        let mut head = [0; 30];
        self.file.seek(SeekFrom::Start(piece.at))?;
        self.file.read_exact(&mut head)?;
        ensure!(head.starts_with(b"PK\x03\x04"), "The archive is damaged.");
        let skip = small(&head, 26)? + small(&head, 28)?;
        self.file.seek(SeekFrom::Current(skip as i64))?;
        let body = (&mut self.file).take(piece.size);
        let mut out = Vec::new();
        let read = if piece.packed {
            DeflateDecoder::new(body).take(MOST).read_to_end(&mut out)?
        } else {
            body.take(MOST).read_to_end(&mut out)?
        };
        ensure!((read as u64) < MOST, "{} is too large.", piece.name);
        Ok(out)
    }
}

/// Writes files as they are: pictures are packed already. Names have to be plain ASCII.
pub fn write(path: &Path, files: impl Iterator<Item = Result<(String, Vec<u8>)>>) -> Result<()> {
    let mut out = BufWriter::new(File::create(path)?);
    let (mut list, mut at, mut count) = (Vec::new(), 0u32, 0u16);
    for file in files {
        let (name, body) = file?;
        let mut crc = Crc::new();
        crc.update(&body);
        let size = u32::try_from(body.len())?;
        // From the version needed to the length of the extra field, the same in both places.
        let mut about = Vec::new();
        about.extend([20, 0, 0, 0, 0, 0, 0, 0, 0x21, 0]);
        about.extend(crc.sum().to_le_bytes());
        about.extend(size.to_le_bytes());
        about.extend(size.to_le_bytes());
        about.extend(u16::try_from(name.len())?.to_le_bytes());
        about.extend([0, 0]);
        out.write_all(b"PK\x03\x04")?;
        out.write_all(&about)?;
        out.write_all(name.as_bytes())?;
        out.write_all(&body)?;
        list.extend(b"PK\x01\x02\x14\x00");
        list.extend(&about);
        list.extend([0; 10]);
        list.extend(at.to_le_bytes());
        list.extend(name.as_bytes());
        at = (30 + name.len() as u32)
            .checked_add(size)
            .and_then(|more| at.checked_add(more))
            .context("That is too much for one file.")?;
        count += 1;
    }
    out.write_all(&list)?;
    out.write_all(b"PK\x05\x06\0\0\0\0")?;
    out.write_all(&count.to_le_bytes())?;
    out.write_all(&count.to_le_bytes())?;
    out.write_all(&u32::try_from(list.len())?.to_le_bytes())?;
    out.write_all(&at.to_le_bytes())?;
    out.write_all(&[0, 0])?;
    out.into_inner().context("The file was not finished.")?.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_it_writes_and_nothing_broken() {
        let path = std::env::temp_dir().join(format!("komado-cbz-{}.cbz", std::process::id()));
        let files = [("0001.jpg", vec![7; 5000]), ("0002.png", Vec::new()), ("ComicInfo.xml", b"<a/>".to_vec())];
        write(&path, files.iter().cloned().map(|(name, body)| Ok((name.to_owned(), body)))).unwrap();
        let mut reader = Reader::open(&path).unwrap();
        let pieces = reader.pieces.clone();
        assert_eq!(pieces.len(), 3);
        for (piece, (name, body)) in pieces.iter().zip(&files) {
            assert_eq!((piece.name.as_str(), &reader.read(piece).unwrap()), (*name, body));
        }
        let whole = std::fs::read(&path).unwrap();
        for end in [0, 10, whole.len() - 30] {
            std::fs::write(&path, &whole[..end]).unwrap();
            assert!(Reader::open(&path).is_err());
        }
        // Packed by another program.
        std::fs::write(&path, include_bytes!("../tests/packed.cbz")).unwrap();
        let mut reader = Reader::open(&path).unwrap();
        let piece = reader.pieces[0].clone();
        assert_eq!((piece.name.as_str(), reader.read(&piece).unwrap()), ("a/1.txt", b"page ".repeat(200)));
        std::fs::remove_file(path).ok();
    }
}
