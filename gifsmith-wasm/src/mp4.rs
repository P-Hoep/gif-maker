//! Minimal ISO-BMFF (MP4 / MOV) demuxer for the WebCodecs fast path.
//!
//! It parses only what `VideoDecoder` needs from the first video track: the codec string,
//! the decoder configuration record, and the sample table (byte ranges, timestamps,
//! keyframes). Anything unusual (fragmented files, encrypted or unknown codecs) returns an
//! error and the caller falls back to the seek-based `<video>` path.

/// One encoded video sample, in decode order.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub offset: u64,
    pub size: u32,
    /// Presentation time in media timescale units, after edit-list adjustment.
    pub pts: i64,
    pub duration: u32,
    pub keyframe: bool,
}

#[derive(Debug, Clone)]
pub struct VideoTrack {
    /// WebCodecs codec string, e.g. `avc1.640028`.
    pub codec: String,
    /// avcC / hvcC / av1C payload passed as `description`.
    pub description: Option<Vec<u8>>,
    pub coded_width: u32,
    pub coded_height: u32,
    /// Clockwise rotation from the track matrix: 0, 90, 180 or 270.
    pub rotation: u32,
    pub timescale: u32,
    pub samples: Vec<Sample>,
}

impl VideoTrack {
    /// Display size after rotation.
    pub fn display_size(&self) -> (u32, u32) {
        if self.rotation % 180 == 90 {
            (self.coded_height, self.coded_width)
        } else {
            (self.coded_width, self.coded_height)
        }
    }

    pub fn to_micros(&self, t: i64) -> f64 {
        t as f64 * 1_000_000.0 / self.timescale as f64
    }

    /// Indices `[start, end)` of samples (decode order) needed to present every frame in
    /// `[from_s, to_s]`: from the last keyframe at or before `from_s` to the end of the GOP
    /// that contains `to_s`.
    pub fn sample_range_for(&self, from_s: f64, to_s: f64) -> (usize, usize) {
        let from = (from_s * self.timescale as f64).floor() as i64;
        let to = (to_s * self.timescale as f64).ceil() as i64;
        let mut start = 0;
        for (i, s) in self.samples.iter().enumerate() {
            if s.keyframe && s.pts <= from {
                start = i;
            }
        }
        let mut end = self.samples.len();
        for (i, s) in self.samples.iter().enumerate().skip(start + 1) {
            if s.keyframe && s.pts > to {
                end = i;
                break;
            }
        }
        (start, end)
    }
}

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }
    fn need(&self, n: usize) -> Result<(), String> {
        if self.pos + n > self.buf.len() {
            Err("MP4 box is truncated.".to_string())
        } else {
            Ok(())
        }
    }
    fn skip(&mut self, n: usize) -> Result<(), String> {
        self.need(n)?;
        self.pos += n;
        Ok(())
    }
    fn u8(&mut self) -> Result<u8, String> {
        self.need(1)?;
        self.pos += 1;
        Ok(self.buf[self.pos - 1])
    }
    fn u16(&mut self) -> Result<u16, String> {
        self.need(2)?;
        let v = u16::from_be_bytes([self.buf[self.pos], self.buf[self.pos + 1]]);
        self.pos += 2;
        Ok(v)
    }
    fn u32(&mut self) -> Result<u32, String> {
        self.need(4)?;
        let b = &self.buf[self.pos..self.pos + 4];
        self.pos += 4;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn u64(&mut self) -> Result<u64, String> {
        Ok(((self.u32()? as u64) << 32) | self.u32()? as u64)
    }
    fn i32(&mut self) -> Result<i32, String> {
        Ok(self.u32()? as i32)
    }
}

/// Iterates the child boxes of `buf` as `(fourcc, payload)`.
fn boxes(buf: &[u8]) -> impl Iterator<Item = Result<([u8; 4], &[u8]), String>> {
    let mut pos = 0usize;
    std::iter::from_fn(move || {
        if pos + 8 > buf.len() {
            return None;
        }
        let size32 = u32::from_be_bytes(buf[pos..pos + 4].try_into().unwrap()) as u64;
        let kind: [u8; 4] = buf[pos + 4..pos + 8].try_into().unwrap();
        let (header, size) = match size32 {
            0 => (8u64, (buf.len() - pos) as u64),
            1 => {
                if pos + 16 > buf.len() {
                    return Some(Err("MP4 box is truncated.".to_string()));
                }
                (16, u64::from_be_bytes(buf[pos + 8..pos + 16].try_into().unwrap()))
            }
            n => (8, n),
        };
        if size < header || pos as u64 + size > buf.len() as u64 {
            pos = buf.len();
            return Some(Err("MP4 box size is invalid.".to_string()));
        }
        let payload = &buf[pos + header as usize..pos + size as usize];
        pos += size as usize;
        Some(Ok((kind, payload)))
    })
}

fn child<'a>(buf: &'a [u8], kind: &[u8; 4]) -> Result<Option<&'a [u8]>, String> {
    for b in boxes(buf) {
        let (k, payload) = b?;
        if &k == kind {
            return Ok(Some(payload));
        }
    }
    Ok(None)
}

fn require<'a>(buf: &'a [u8], kind: &[u8; 4]) -> Result<&'a [u8], String> {
    child(buf, kind)?.ok_or_else(|| format!("MP4 is missing a '{}' box.", String::from_utf8_lossy(kind)))
}

/// Parses a top-level box header from the first 8–16 bytes at a file offset.
/// Returns `(fourcc, header_len, box_size)`; a size of 0 means "extends to end of file".
pub fn top_level_box_header(bytes: &[u8]) -> Option<([u8; 4], u64, u64)> {
    if bytes.len() < 8 {
        return None;
    }
    let size32 = u32::from_be_bytes(bytes[0..4].try_into().ok()?) as u64;
    let kind: [u8; 4] = bytes[4..8].try_into().ok()?;
    match size32 {
        1 if bytes.len() >= 16 => Some((kind, 16, u64::from_be_bytes(bytes[8..16].try_into().ok()?))),
        1 => None,
        n => Some((kind, 8, n)), // 0 = to end of file; caller handles
    }
}

/// Parses a complete `moov` payload (box contents, without its 8-byte header).
pub fn parse_moov(moov: &[u8]) -> Result<VideoTrack, String> {
    if child(moov, b"mvex")?.is_some() {
        return Err("Fragmented MP4 is not supported by the fast path.".to_string());
    }
    let movie_timescale = {
        let mvhd = require(moov, b"mvhd")?;
        let mut r = Reader::new(mvhd);
        let version = r.u8()?;
        r.skip(3)?;
        if version == 1 {
            r.skip(16)?;
        } else {
            r.skip(8)?;
        }
        r.u32()?.max(1)
    };

    for b in boxes(moov) {
        let (kind, trak) = b?;
        if &kind != b"trak" {
            continue;
        }
        let mdia = require(trak, b"mdia")?;
        let hdlr = require(mdia, b"hdlr")?;
        if hdlr.len() < 12 || &hdlr[8..12] != b"vide" {
            continue;
        }
        return parse_video_trak(trak, mdia, movie_timescale);
    }
    Err("No video track found.".to_string())
}

fn parse_video_trak(trak: &[u8], mdia: &[u8], movie_timescale: u32) -> Result<VideoTrack, String> {
    let rotation = parse_tkhd_rotation(require(trak, b"tkhd")?)?;

    let timescale = {
        let mdhd = require(mdia, b"mdhd")?;
        let mut r = Reader::new(mdhd);
        let version = r.u8()?;
        r.skip(3)?;
        r.skip(if version == 1 { 16 } else { 8 })?;
        r.u32()?.max(1)
    };

    let stbl = require(require(mdia, b"minf")?, b"stbl")?;

    let (codec, description, coded_width, coded_height) = parse_stsd(require(stbl, b"stsd")?)?;

    // Decode timestamps
    let mut deltas: Vec<u32> = Vec::new();
    {
        let mut r = Reader::new(require(stbl, b"stts")?);
        r.skip(4)?;
        let n = r.u32()?;
        for _ in 0..n {
            let count = r.u32()?;
            let delta = r.u32()?;
            if deltas.len() as u64 + count as u64 > 10_000_000 {
                return Err("MP4 sample table is too large.".to_string());
            }
            deltas.extend(std::iter::repeat(delta).take(count as usize));
        }
    }
    let sample_count = deltas.len();

    // Sizes
    let sizes: Vec<u32> = {
        let stsz = child(stbl, b"stsz")?
            .ok_or_else(|| "Compact sample sizes (stz2) are not supported.".to_string())?;
        let mut r = Reader::new(stsz);
        r.skip(4)?;
        let uniform = r.u32()?;
        let n = r.u32()? as usize;
        if n != sample_count {
            return Err("MP4 sample tables disagree.".to_string());
        }
        if uniform != 0 {
            vec![uniform; n]
        } else {
            (0..n).map(|_| r.u32()).collect::<Result<_, _>>()?
        }
    };

    // Chunk offsets
    let chunk_offsets: Vec<u64> = if let Some(stco) = child(stbl, b"stco")? {
        let mut r = Reader::new(stco);
        r.skip(4)?;
        let n = r.u32()?;
        (0..n).map(|_| r.u32().map(|v| v as u64)).collect::<Result<_, _>>()?
    } else {
        let mut r = Reader::new(require(stbl, b"co64")?);
        r.skip(4)?;
        let n = r.u32()?;
        (0..n).map(|_| r.u64()).collect::<Result<_, _>>()?
    };

    // Sample-to-chunk -> per-sample offsets
    let mut offsets = Vec::with_capacity(sample_count);
    {
        let mut r = Reader::new(require(stbl, b"stsc")?);
        r.skip(4)?;
        let n = r.u32()? as usize;
        let mut entries = Vec::with_capacity(n);
        for _ in 0..n {
            let first_chunk = r.u32()?;
            let per_chunk = r.u32()?;
            r.skip(4)?;
            entries.push((first_chunk.max(1) as usize - 1, per_chunk as usize));
        }
        let mut sample = 0usize;
        for (ei, &(first, per)) in entries.iter().enumerate() {
            let last = entries
                .get(ei + 1)
                .map(|e| e.0)
                .unwrap_or(chunk_offsets.len());
            for chunk in first..last.min(chunk_offsets.len()) {
                let mut off = chunk_offsets[chunk];
                for _ in 0..per {
                    if sample >= sample_count {
                        break;
                    }
                    offsets.push(off);
                    off += sizes[sample] as u64;
                    sample += 1;
                }
            }
        }
        if offsets.len() != sample_count {
            return Err("MP4 chunk table doesn't cover every sample.".to_string());
        }
    }

    // Composition offsets
    let mut cts_offsets = vec![0i64; sample_count];
    if let Some(ctts) = child(stbl, b"ctts")? {
        let mut r = Reader::new(ctts);
        let version = r.u8()?;
        r.skip(3)?;
        let n = r.u32()?;
        let mut i = 0usize;
        for _ in 0..n {
            let count = r.u32()? as usize;
            let off = if version == 0 { r.u32()? as i64 } else { r.i32()? as i64 };
            for _ in 0..count {
                if i < sample_count {
                    cts_offsets[i] = off;
                    i += 1;
                }
            }
        }
    }

    // Sync samples (absent = every sample is a keyframe)
    let mut keyframes = vec![child(stbl, b"stss")?.is_none(); sample_count];
    if let Some(stss) = child(stbl, b"stss")? {
        let mut r = Reader::new(stss);
        r.skip(4)?;
        let n = r.u32()?;
        for _ in 0..n {
            let idx = r.u32()? as usize;
            if idx >= 1 && idx <= sample_count {
                keyframes[idx - 1] = true;
            }
        }
    }

    // Edit list: shift so presentation starts where the <video> element starts.
    let mut shift: i64 = 0;
    if let Some(edts) = child(trak, b"edts")? {
        if let Some(elst) = child(edts, b"elst")? {
            let mut r = Reader::new(elst);
            let version = r.u8()?;
            r.skip(3)?;
            let n = r.u32()?;
            let mut empty: i64 = 0;
            for _ in 0..n {
                let (dur, media_time) = if version == 1 {
                    (r.u64()? as i64, r.u64()? as i64)
                } else {
                    (r.u32()? as i64, r.i32()? as i64)
                };
                r.skip(4)?;
                if media_time == -1 {
                    empty += dur * timescale as i64 / movie_timescale as i64;
                } else {
                    shift = empty - media_time;
                    break;
                }
            }
        }
    }

    let mut samples = Vec::with_capacity(sample_count);
    let mut dts: i64 = 0;
    for i in 0..sample_count {
        samples.push(Sample {
            offset: offsets[i],
            size: sizes[i],
            pts: dts + cts_offsets[i] + shift,
            duration: deltas[i],
            keyframe: keyframes[i],
        });
        dts += deltas[i] as i64;
    }
    if samples.is_empty() {
        return Err("Video track has no samples (fragmented MP4?).".to_string());
    }

    Ok(VideoTrack {
        codec,
        description,
        coded_width,
        coded_height,
        rotation,
        timescale,
        samples,
    })
}

fn parse_tkhd_rotation(tkhd: &[u8]) -> Result<u32, String> {
    let mut r = Reader::new(tkhd);
    let version = r.u8()?;
    r.skip(3)?;
    // times + track id + reserved + duration
    r.skip(if version == 1 { 8 + 8 + 4 + 4 + 8 } else { 4 + 4 + 4 + 4 + 4 })?;
    r.skip(8 + 2 + 2 + 2 + 2)?; // reserved, layer, alt group, volume, reserved
    let a = r.i32()?;
    let b = r.i32()?;
    let _u = r.i32()?;
    let c = r.i32()?;
    let d = r.i32()?;
    let one = 0x0001_0000;
    Ok(match (a, b, c, d) {
        (0, x, y, 0) if x == one && y == -one => 90,
        (x, 0, 0, y) if x == -one && y == -one => 180,
        (0, x, y, 0) if x == -one && y == one => 270,
        _ => 0,
    })
}

fn parse_stsd(stsd: &[u8]) -> Result<(String, Option<Vec<u8>>, u32, u32), String> {
    let mut r = Reader::new(stsd);
    r.skip(4)?;
    if r.u32()? == 0 {
        return Err("MP4 has no sample description.".to_string());
    }
    let entries = &stsd[8..];
    let (kind, entry) = boxes(entries)
        .next()
        .ok_or_else(|| "MP4 sample description is empty.".to_string())??;
    // VisualSampleEntry: 6 reserved + 2 dref + 16 pre-defined, then width/height, then 50 bytes.
    let mut r = Reader::new(entry);
    r.skip(24)?;
    let width = r.u16()? as u32;
    let height = r.u16()? as u32;
    let children = entry
        .get(78..)
        .ok_or_else(|| "MP4 sample entry is truncated.".to_string())?;
    let fourcc = String::from_utf8_lossy(&kind).to_string();

    let (codec, description) = match &kind {
        b"avc1" | b"avc3" => {
            let avcc = require(children, b"avcC")?;
            if avcc.len() < 4 {
                return Err("avcC is truncated.".to_string());
            }
            (
                format!("{fourcc}.{:02x}{:02x}{:02x}", avcc[1], avcc[2], avcc[3]),
                Some(avcc.to_vec()),
            )
        }
        b"hvc1" | b"hev1" => {
            let hvcc = require(children, b"hvcC")?;
            (hevc_codec_string(&fourcc, hvcc)?, Some(hvcc.to_vec()))
        }
        b"vp09" => {
            let vpcc = require(children, b"vpcC")?;
            if vpcc.len() < 7 {
                return Err("vpcC is truncated.".to_string());
            }
            let bit_depth = vpcc[6] >> 4;
            (
                format!("vp09.{:02}.{:02}.{:02}", vpcc[4], vpcc[5], bit_depth),
                None,
            )
        }
        b"av01" => {
            let av1c = require(children, b"av1C")?;
            if av1c.len() < 3 {
                return Err("av1C is truncated.".to_string());
            }
            let profile = av1c[1] >> 5;
            let level = av1c[1] & 0x1f;
            let tier = if av1c[2] & 0x80 != 0 { 'H' } else { 'M' };
            let high = av1c[2] & 0x40 != 0;
            let twelve = av1c[2] & 0x20 != 0;
            let depth = if high && twelve { 12 } else if high { 10 } else { 8 };
            (
                format!("av01.{profile}.{level:02}{tier}.{depth:02}"),
                Some(av1c.to_vec()),
            )
        }
        _ => return Err(format!("Codec '{fourcc}' is not supported by the fast path.")),
    };
    Ok((codec, description, width, height))
}

fn hevc_codec_string(fourcc: &str, hvcc: &[u8]) -> Result<String, String> {
    if hvcc.len() < 13 {
        return Err("hvcC is truncated.".to_string());
    }
    let space = ["", "A", "B", "C"][(hvcc[1] >> 6) as usize];
    let tier = if hvcc[1] & 0x20 != 0 { 'H' } else { 'L' };
    let profile_idc = hvcc[1] & 0x1f;
    let compat = u32::from_be_bytes([hvcc[2], hvcc[3], hvcc[4], hvcc[5]]).reverse_bits();
    let level = hvcc[12];
    let mut constraints: Vec<u8> = hvcc[6..12].to_vec();
    while constraints.last() == Some(&0) {
        constraints.pop();
    }
    let mut s = format!("{fourcc}.{space}{profile_idc}.{compat:X}.{tier}{level}");
    for c in constraints {
        s.push_str(&format!(".{c:X}"));
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bx(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut v = ((payload.len() + 8) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(kind);
        v.extend_from_slice(payload);
        v
    }

    fn full(version: u8, body: &[u8]) -> Vec<u8> {
        let mut v = vec![version, 0, 0, 0];
        v.extend_from_slice(body);
        v
    }

    fn u32s(vals: &[u32]) -> Vec<u8> {
        vals.iter().flat_map(|v| v.to_be_bytes()).collect()
    }

    /// Builds a tiny moov: 6 samples, 2 chunks, keyframes at 1 and 4, B-frame style ctts,
    /// an edit list with media_time 512, and a 90° rotation matrix.
    fn sample_moov() -> Vec<u8> {
        let mvhd = full(0, &u32s(&[0, 0, 1000, 6000]));
        let one = 0x0001_0000u32;
        let mut tkhd_body = u32s(&[0, 0, 1, 0, 6000]);
        tkhd_body.extend_from_slice(&[0u8; 16]);
        tkhd_body.extend(u32s(&[0, one, 0, (-(one as i32)) as u32, 0, 0, 0, 0, 0x4000_0000]));
        let tkhd = full(0, &tkhd_body);
        let elst = full(0, &u32s(&[1, 6000, 512, 0x0001_0000]));
        let edts = bx(b"edts", &bx(b"elst", &elst));
        let mdhd = full(0, &u32s(&[0, 0, 12800, 6 * 512, 0]));
        let mut hdlr_body = vec![0u8; 4];
        hdlr_body.extend_from_slice(b"vide");
        hdlr_body.extend_from_slice(&[0u8; 13]);
        let hdlr = full(0, &hdlr_body);

        let mut entry = vec![0u8; 24];
        entry.extend_from_slice(&1920u16.to_be_bytes());
        entry.extend_from_slice(&1080u16.to_be_bytes());
        entry.extend_from_slice(&[0u8; 50]);
        entry.extend(bx(b"avcC", &[1, 0x64, 0x00, 0x28, 0xff, 0xe1]));
        let stsd = full(0, &[u32s(&[1]), bx(b"avc1", &entry)].concat());
        let stts = full(0, &u32s(&[1, 6, 512]));
        let ctts = full(0, &u32s(&[1, 6, 1024]));
        let stss = full(0, &u32s(&[2, 1, 4]));
        let stsz = full(0, &u32s(&[0, 6, 10, 11, 12, 13, 14, 15]));
        let stsc = full(0, &u32s(&[1, 1, 3, 1]));
        let stco = full(0, &u32s(&[2, 1000, 5000]));
        let stbl = bx(
            b"stbl",
            &[
                bx(b"stsd", &stsd),
                bx(b"stts", &stts),
                bx(b"ctts", &ctts),
                bx(b"stss", &stss),
                bx(b"stsz", &stsz),
                bx(b"stsc", &stsc),
                bx(b"stco", &stco),
            ]
            .concat(),
        );
        let minf = bx(b"minf", &stbl);
        let mdia = bx(
            b"mdia",
            &[bx(b"mdhd", &mdhd), bx(b"hdlr", &hdlr), minf].concat(),
        );
        let trak = bx(b"trak", &[bx(b"tkhd", &tkhd), edts, mdia].concat());
        [bx(b"mvhd", &mvhd), trak].concat()
    }

    #[test]
    fn parses_sample_tables_edit_list_and_rotation() {
        let t = parse_moov(&sample_moov()).expect("parse");
        assert_eq!(t.codec, "avc1.640028");
        assert_eq!(t.description.as_deref(), Some(&[1, 0x64, 0, 0x28, 0xff, 0xe1][..]));
        assert_eq!((t.coded_width, t.coded_height), (1920, 1080));
        assert_eq!(t.rotation, 90);
        assert_eq!(t.display_size(), (1080, 1920));
        assert_eq!(t.timescale, 12800);
        let offs: Vec<u64> = t.samples.iter().map(|s| s.offset).collect();
        assert_eq!(offs, vec![1000, 1010, 1021, 5000, 5013, 5027]);
        let sizes: Vec<u32> = t.samples.iter().map(|s| s.size).collect();
        assert_eq!(sizes, vec![10, 11, 12, 13, 14, 15]);
        // pts = dts + ctts(1024) - media_time(512)
        let pts: Vec<i64> = t.samples.iter().map(|s| s.pts).collect();
        assert_eq!(pts, vec![512, 1024, 1536, 2048, 2560, 3072]);
        let keys: Vec<bool> = t.samples.iter().map(|s| s.keyframe).collect();
        assert_eq!(keys, vec![true, false, false, true, false, false]);
    }

    #[test]
    fn sample_range_spans_gops() {
        let t = parse_moov(&sample_moov()).unwrap();
        // 0.1s = 1280 ticks: starts at keyframe 0, ends before keyframe at pts 2048.
        assert_eq!(t.sample_range_for(0.1, 0.12), (0, 3));
        // 0.17s = 2176 ticks: starts at keyframe 3 and runs to the end.
        assert_eq!(t.sample_range_for(0.17, 0.2), (3, 6));
    }

    #[test]
    fn hevc_codec_string_matches_reference() {
        // Main profile, level 120 (4.0): typical iPhone HEVC.
        let mut hvcc = vec![1u8, 0x01, 0x60, 0, 0, 0, 0x90, 0, 0, 0, 0, 0, 120];
        hvcc.extend_from_slice(&[0u8; 10]);
        assert_eq!(hevc_codec_string("hvc1", &hvcc).unwrap(), "hvc1.1.6.L120.90");
    }

    #[test]
    fn rejects_fragmented_files() {
        let moov = [sample_moov(), bx(b"mvex", &[])].concat();
        assert!(parse_moov(&moov).is_err());
    }
}
