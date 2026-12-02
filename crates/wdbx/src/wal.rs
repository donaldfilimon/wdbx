//! Segmented append-only Write-Ahead Log with CRC32 + SHA-256 chain & torn-tail recovery.

use crate::error::{Result, WdbxError};
use crate::fsutil::DirLock;
use crate::schema::{WalKind, WalRecord};
use crc32fast::Hasher as Crc32;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const HEADER_LEN: usize = 89; // 4 len + 4 crc + 8 seq + 8 ts + 1 kind + 32 prev + 32 hash
const DEFAULT_SEGMENT_MAX_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsyncPolicy {
    Always,
    EveryN(Duration),
    Never,
}

#[derive(Debug, Clone, Default)]
pub struct WalOpenReport {
    pub segments: usize,
    pub records_read: usize,
    pub truncated_tail_bytes: u64,
    pub head_seq: u64,
    pub head_hash: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalChainIssue {
    pub segment: PathBuf,
    pub offset: u64,
    pub seq: Option<u64>,
    pub detail: String,
}

pub struct WalWriter {
    dir: PathBuf,
    _lock: DirLock,
    current_segment_idx: u32,
    current_file: File,
    current_size: u64,
    segment_max_bytes: u64,
    fsync_policy: FsyncPolicy,
    last_fsync: Instant,
    write_uncertain: bool,
    pub head_seq: u64,
    pub head_hash: [u8; 32],
}

impl WalWriter {
    pub fn open(
        dir: &Path,
        fsync_policy: FsyncPolicy,
    ) -> Result<(Self, Vec<WalRecord>, WalOpenReport)> {
        fs::create_dir_all(dir)?;
        let lock = DirLock::acquire(&dir.join("wdbx.lock"))?;

        let mut segments = list_segments(dir)?;
        if segments.is_empty() {
            let p = segment_path(dir, 1);
            let f = OpenOptions::new()
                .create(true)
                .read(true)
                .write(true)
                .truncate(false)
                .open(&p)?;
            segments.push((1, p.clone()));
            drop(f);
        }

        let mut records = Vec::new();
        let mut prev_hash = [0u8; 32];
        let mut expected_seq = 1u64;
        let mut truncated_tail_bytes = 0u64;

        let seg_count = segments.len();
        for (idx_pos, (_, seg_path)) in segments.iter().enumerate() {
            let is_last = idx_pos + 1 == seg_count;
            let bytes = fs::read(seg_path)?;
            let mut cursor = 0usize;
            while cursor < bytes.len() {
                let remaining = bytes.len() - cursor;
                if remaining < HEADER_LEN {
                    if is_last {
                        truncated_tail_bytes += remaining as u64;
                        truncate_file(seg_path, cursor as u64)?;
                        break;
                    } else {
                        return Err(WdbxError::WalCorrupt {
                            offset: cursor as u64,
                            detail: format!(
                                "truncated header in non-terminal segment {}",
                                seg_path.display()
                            ),
                        });
                    }
                }
                let len =
                    u32::from_le_bytes(bytes[cursor..cursor + 4].try_into().unwrap()) as usize;
                let total_rec_len = HEADER_LEN.saturating_add(len);
                if remaining < total_rec_len {
                    if is_last {
                        truncated_tail_bytes += remaining as u64;
                        truncate_file(seg_path, cursor as u64)?;
                        break;
                    } else {
                        return Err(WdbxError::WalCorrupt {
                            offset: cursor as u64,
                            detail: format!(
                                "truncated payload in non-terminal segment {}",
                                seg_path.display()
                            ),
                        });
                    }
                }

                let crc_stored =
                    u32::from_le_bytes(bytes[cursor + 4..cursor + 8].try_into().unwrap());
                let body_start = cursor + 8;
                let body_end = cursor + total_rec_len;
                let crc_actual = compute_crc(&bytes[body_start..body_end]);
                if crc_stored != crc_actual {
                    return Err(WdbxError::WalCorrupt {
                        offset: cursor as u64,
                        detail: format!(
                            "CRC32 mismatch at seq_candidate={expected_seq}: stored={crc_stored:#x}, actual={crc_actual:#x}"
                        ),
                    });
                }

                let seq = u64::from_le_bytes(bytes[cursor + 8..cursor + 16].try_into().unwrap());
                let ts_ms = i64::from_le_bytes(bytes[cursor + 16..cursor + 24].try_into().unwrap());
                let kind = WalKind::from_u8(bytes[cursor + 24])?;
                let mut rec_prev = [0u8; 32];
                rec_prev.copy_from_slice(&bytes[cursor + 25..cursor + 57]);
                let mut rec_hash = [0u8; 32];
                rec_hash.copy_from_slice(&bytes[cursor + 57..cursor + 89]);
                let payload_bytes = bytes[cursor + HEADER_LEN..body_end].to_vec();

                if seq != expected_seq {
                    return Err(WdbxError::WalCorrupt {
                        offset: cursor as u64,
                        detail: format!("expected seq {expected_seq}, found {seq}"),
                    });
                }
                if rec_prev != prev_hash {
                    return Err(WdbxError::WalCorrupt {
                        offset: cursor as u64,
                        detail: format!("prev_hash break at seq {seq}"),
                    });
                }
                let expected_hash = WalRecord::compute_hash(&rec_prev, seq, kind, &payload_bytes);
                if rec_hash != expected_hash {
                    return Err(WdbxError::WalCorrupt {
                        offset: cursor as u64,
                        detail: format!("hash mismatch at seq {seq}"),
                    });
                }

                prev_hash = rec_hash;
                expected_seq += 1;
                records.push(WalRecord {
                    seq,
                    ts_ms,
                    kind,
                    prev_hash: rec_prev,
                    hash: rec_hash,
                    payload_bytes,
                });
                cursor = body_end;
            }
        }

        let (last_idx, last_path) = segments.last().unwrap().clone();
        let mut current_file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&last_path)?;
        let current_size = current_file.seek(SeekFrom::End(0))?;

        let head_seq = expected_seq - 1;
        let report = WalOpenReport {
            segments: segments.len(),
            records_read: records.len(),
            truncated_tail_bytes,
            head_seq,
            head_hash: prev_hash,
        };

        let writer = Self {
            dir: dir.to_path_buf(),
            _lock: lock,
            current_segment_idx: last_idx,
            current_file,
            current_size,
            segment_max_bytes: DEFAULT_SEGMENT_MAX_BYTES,
            fsync_policy,
            last_fsync: Instant::now(),
            write_uncertain: false,
            head_seq,
            head_hash: prev_hash,
        };
        Ok((writer, records, report))
    }

    pub fn append(
        &mut self,
        ts_ms: i64,
        kind: WalKind,
        payload_bytes: Vec<u8>,
    ) -> Result<WalRecord> {
        let next_seq = self.head_seq + 1;
        let prev_hash = self.head_hash;
        let hash = WalRecord::compute_hash(&prev_hash, next_seq, kind, &payload_bytes);

        let record_len = HEADER_LEN + payload_bytes.len();
        let mut buf = Vec::with_capacity(record_len);
        let len_u32 = u32::try_from(payload_bytes.len())
            .map_err(|_| WdbxError::InvalidArgument("WAL payload exceeds u32::MAX".into()))?;
        buf.extend_from_slice(&len_u32.to_le_bytes());
        buf.extend_from_slice(&[0u8; 4]); // placeholder for crc32
        buf.extend_from_slice(&next_seq.to_le_bytes());
        buf.extend_from_slice(&ts_ms.to_le_bytes());
        buf.push(kind as u8);
        buf.extend_from_slice(&prev_hash);
        buf.extend_from_slice(&hash);
        buf.extend_from_slice(&payload_bytes);

        let crc = compute_crc(&buf[8..]);
        buf[4..8].copy_from_slice(&crc.to_le_bytes());

        self.begin_write()?;
        if self.current_size > 0 && self.current_size + (record_len as u64) > self.segment_max_bytes
        {
            self.roll_segment()?;
        }
        self.current_file.write_all(&buf)?;
        self.current_size += buf.len() as u64;
        self.maybe_sync()?;

        self.head_seq = next_seq;
        self.head_hash = hash;
        self.write_uncertain = false;

        Ok(WalRecord {
            seq: next_seq,
            ts_ms,
            kind,
            prev_hash,
            hash,
            payload_bytes,
        })
    }

    pub fn append_batch(
        &mut self,
        entries: Vec<(i64, WalKind, Vec<u8>)>,
    ) -> Result<Vec<WalRecord>> {
        if entries.is_empty() {
            return Ok(Vec::new());
        }
        let mut seq = self.head_seq;
        let mut prev_hash = self.head_hash;
        let mut cur_size = self.current_size;
        let mut seg_buf = Vec::with_capacity(entries.len().min(1024) * 256);
        let mut records = Vec::with_capacity(entries.len());

        if entries
            .iter()
            .any(|(_, _, payload)| u32::try_from(payload.len()).is_err())
        {
            return Err(WdbxError::InvalidArgument(
                "WAL payload exceeds u32::MAX".into(),
            ));
        }
        self.begin_write()?;
        for (ts_ms, kind, payload_bytes) in entries {
            seq += 1;
            let hash = WalRecord::compute_hash(&prev_hash, seq, kind, &payload_bytes);
            let record_len = HEADER_LEN + payload_bytes.len();
            if cur_size > 0 && cur_size + (record_len as u64) > self.segment_max_bytes {
                if !seg_buf.is_empty() {
                    self.current_file.write_all(&seg_buf)?;
                    seg_buf.clear();
                }
                self.current_size = cur_size;
                self.roll_segment()?;
                cur_size = 0;
            }

            encode_frame_into(
                &mut seg_buf,
                seq,
                ts_ms,
                kind,
                &prev_hash,
                &hash,
                &payload_bytes,
            )?;

            cur_size += record_len as u64;
            records.push(WalRecord {
                seq,
                ts_ms,
                kind,
                prev_hash,
                hash,
                payload_bytes,
            });
            prev_hash = hash;
        }

        if !seg_buf.is_empty() {
            self.current_file.write_all(&seg_buf)?;
            self.current_size = cur_size;
        }
        self.maybe_sync()?;
        self.head_seq = seq;
        self.head_hash = prev_hash;
        self.write_uncertain = false;
        Ok(records)
    }

    /// Appends records produced by another writer (replication), byte-identically. Every record
    /// must continue this WAL's chain (seq, prev_hash, recomputed hash); the batch is rejected
    /// whole, before any write, at the first record that does not. Always fsynced.
    pub fn append_raw_batch(&mut self, recs: &[WalRecord]) -> Result<()> {
        let mut seq = self.head_seq;
        let mut prev = self.head_hash;
        for r in recs {
            if u32::try_from(r.payload_bytes.len()).is_err() {
                return Err(WdbxError::InvalidArgument(
                    "WAL payload exceeds u32::MAX".into(),
                ));
            }
            if r.seq != seq + 1 {
                return Err(WdbxError::WalCorrupt {
                    offset: 0,
                    detail: format!(
                        "replicated record out of order: expected seq {}, got {}",
                        seq + 1,
                        r.seq
                    ),
                });
            }
            if r.prev_hash != prev {
                return Err(WdbxError::WalCorrupt {
                    offset: 0,
                    detail: format!("replicated record breaks the chain at seq {}", r.seq),
                });
            }
            if WalRecord::compute_hash(&r.prev_hash, r.seq, r.kind, &r.payload_bytes) != r.hash {
                return Err(WdbxError::WalCorrupt {
                    offset: 0,
                    detail: format!("replicated record hash mismatch at seq {}", r.seq),
                });
            }
            seq = r.seq;
            prev = r.hash;
        }
        self.begin_write()?;
        let mut seg_buf = Vec::new();
        let mut cur_size = self.current_size;
        for r in recs {
            let record_len = (HEADER_LEN + r.payload_bytes.len()) as u64;
            if cur_size > 0 && cur_size + record_len > self.segment_max_bytes {
                if !seg_buf.is_empty() {
                    self.current_file.write_all(&seg_buf)?;
                    seg_buf.clear();
                }
                self.current_size = cur_size;
                self.roll_segment()?;
                cur_size = 0;
            }
            encode_frame_into(
                &mut seg_buf,
                r.seq,
                r.ts_ms,
                r.kind,
                &r.prev_hash,
                &r.hash,
                &r.payload_bytes,
            )?;
            cur_size += record_len;
        }
        if !seg_buf.is_empty() {
            self.current_file.write_all(&seg_buf)?;
            self.current_size = cur_size;
        }
        self.current_file.sync_data()?;
        self.last_fsync = Instant::now();
        self.head_seq = seq;
        self.head_hash = prev;
        self.write_uncertain = false;
        Ok(())
    }

    pub fn flush(&mut self) -> Result<()> {
        self.begin_write()?;
        self.current_file.flush()?;
        self.current_file.sync_data()?;
        self.last_fsync = Instant::now();
        self.write_uncertain = false;
        Ok(())
    }

    // An interrupted write may leave a valid prefix on disk ahead of the in-memory
    // head. Only reopening can recover it without risking duplicate sequences.
    fn begin_write(&mut self) -> Result<()> {
        if self.write_uncertain {
            return Err(std::io::Error::other(
                "WAL write outcome is uncertain; reopen the database",
            )
            .into());
        }
        self.write_uncertain = true;
        Ok(())
    }

    fn maybe_sync(&mut self) -> Result<()> {
        match self.fsync_policy {
            FsyncPolicy::Always => {
                self.current_file.flush()?;
                self.current_file.sync_data()?;
            }
            FsyncPolicy::EveryN(dur) => {
                if self.last_fsync.elapsed() >= dur {
                    self.current_file.flush()?;
                    self.current_file.sync_data()?;
                    self.last_fsync = Instant::now();
                }
            }
            FsyncPolicy::Never => {}
        }
        Ok(())
    }

    fn roll_segment(&mut self) -> Result<()> {
        self.current_file.sync_data()?;
        self.current_segment_idx += 1;
        let path = segment_path(&self.dir, self.current_segment_idx);
        let file = OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(path)?;
        self.current_file = file;
        self.current_size = 0;
        Ok(())
    }
}

/// Non-mutating verification of all WAL segments, pinpointing the exact `seq` and byte offset
/// of the first CRC, sequence, or hash-chain violation.
pub fn verify_wal_segments(dir: &Path) -> Result<std::result::Result<usize, WalChainIssue>> {
    let segments = list_segments(dir)?;
    let mut prev_hash = [0u8; 32];
    let mut expected_seq = 1u64;
    let mut count = 0usize;

    for (_, seg_path) in segments {
        let mut f = File::open(&seg_path)?;
        let mut bytes = Vec::new();
        f.read_to_end(&mut bytes)?;
        let mut cursor = 0usize;
        while cursor < bytes.len() {
            let rem = bytes.len() - cursor;
            if rem < HEADER_LEN {
                return Ok(Err(WalChainIssue {
                    segment: seg_path,
                    offset: cursor as u64,
                    seq: Some(expected_seq),
                    detail: "truncated record header".into(),
                }));
            }
            let len = u32::from_le_bytes(bytes[cursor..cursor + 4].try_into().unwrap()) as usize;
            let total = HEADER_LEN.saturating_add(len);
            if rem < total {
                return Ok(Err(WalChainIssue {
                    segment: seg_path,
                    offset: cursor as u64,
                    seq: Some(expected_seq),
                    detail: "truncated record payload".into(),
                }));
            }
            let crc_stored = u32::from_le_bytes(bytes[cursor + 4..cursor + 8].try_into().unwrap());
            let body_end = cursor + total;
            let crc_actual = compute_crc(&bytes[cursor + 8..body_end]);
            let seq = u64::from_le_bytes(bytes[cursor + 8..cursor + 16].try_into().unwrap());
            if crc_stored != crc_actual {
                return Ok(Err(WalChainIssue {
                    segment: seg_path,
                    offset: cursor as u64,
                    seq: Some(expected_seq),
                    detail: format!(
                        "CRC32 mismatch (stored {crc_stored:#x}, actual {crc_actual:#x})"
                    ),
                }));
            }
            let kind = match WalKind::from_u8(bytes[cursor + 24]) {
                Ok(k) => k,
                Err(e) => {
                    return Ok(Err(WalChainIssue {
                        segment: seg_path,
                        offset: cursor as u64,
                        seq: Some(seq),
                        detail: e.to_string(),
                    }));
                }
            };
            let mut rec_prev = [0u8; 32];
            rec_prev.copy_from_slice(&bytes[cursor + 25..cursor + 57]);
            let mut rec_hash = [0u8; 32];
            rec_hash.copy_from_slice(&bytes[cursor + 57..cursor + 89]);
            let payload_bytes = &bytes[cursor + HEADER_LEN..body_end];

            if seq != expected_seq {
                return Ok(Err(WalChainIssue {
                    segment: seg_path,
                    offset: cursor as u64,
                    seq: Some(expected_seq),
                    detail: format!("sequence gap: expected {expected_seq}, got {seq}"),
                }));
            }
            if rec_prev != prev_hash {
                return Ok(Err(WalChainIssue {
                    segment: seg_path,
                    offset: cursor as u64,
                    seq: Some(seq),
                    detail: "prev_hash mismatch".into(),
                }));
            }
            let expected_hash = WalRecord::compute_hash(&rec_prev, seq, kind, payload_bytes);
            if rec_hash != expected_hash {
                return Ok(Err(WalChainIssue {
                    segment: seg_path,
                    offset: cursor as u64,
                    seq: Some(seq),
                    detail: "WAL hash mismatch".into(),
                }));
            }
            prev_hash = rec_hash;
            expected_seq += 1;
            count += 1;
            cursor = body_end;
        }
    }
    Ok(Ok(count))
}

/// Appends the on-disk framing of one record to `buf`: 4 len, 4 crc, 8 seq, 8 ts, 1 kind,
/// 32 prev hash, 32 hash, payload. The CRC covers everything after itself.
#[allow(clippy::too_many_arguments)]
fn encode_frame_into(
    buf: &mut Vec<u8>,
    seq: u64,
    ts_ms: i64,
    kind: WalKind,
    prev_hash: &[u8; 32],
    hash: &[u8; 32],
    payload: &[u8],
) -> Result<()> {
    let start = buf.len();
    let len_u32 = u32::try_from(payload.len())
        .map_err(|_| WdbxError::InvalidArgument("WAL payload exceeds u32::MAX".into()))?;
    buf.extend_from_slice(&len_u32.to_le_bytes());
    buf.extend_from_slice(&[0u8; 4]);
    buf.extend_from_slice(&seq.to_le_bytes());
    buf.extend_from_slice(&ts_ms.to_le_bytes());
    buf.push(kind as u8);
    buf.extend_from_slice(prev_hash);
    buf.extend_from_slice(hash);
    buf.extend_from_slice(payload);
    let crc = compute_crc(&buf[start + 8..]);
    buf[start + 4..start + 8].copy_from_slice(&crc.to_le_bytes());
    Ok(())
}

/// The exact on-disk bytes of `rec`.
pub fn encode_frame(rec: &WalRecord) -> Result<Vec<u8>> {
    let mut buf = Vec::with_capacity(HEADER_LEN + rec.payload_bytes.len());
    encode_frame_into(
        &mut buf,
        rec.seq,
        rec.ts_ms,
        rec.kind,
        &rec.prev_hash,
        &rec.hash,
        &rec.payload_bytes,
    )?;
    Ok(buf)
}

/// Decodes exactly one frame (length and CRC checked; chain checks are the caller's).
pub fn decode_frame(bytes: &[u8]) -> Result<WalRecord> {
    if bytes.len() < HEADER_LEN {
        return Err(WdbxError::WalCorrupt {
            offset: 0,
            detail: "frame shorter than header".into(),
        });
    }
    let len = u32::from_le_bytes(bytes[0..4].try_into().expect("4 bytes")) as usize;
    if bytes.len() != HEADER_LEN.saturating_add(len) {
        return Err(WdbxError::WalCorrupt {
            offset: 0,
            detail: "frame length does not match its header".into(),
        });
    }
    let crc_stored = u32::from_le_bytes(bytes[4..8].try_into().expect("4 bytes"));
    let seq = u64::from_le_bytes(bytes[8..16].try_into().expect("8 bytes"));
    if compute_crc(&bytes[8..]) != crc_stored {
        return Err(WdbxError::WalCorrupt {
            offset: 0,
            detail: format!("CRC32 mismatch in frame claiming seq {seq}"),
        });
    }
    let mut prev_hash = [0u8; 32];
    prev_hash.copy_from_slice(&bytes[25..57]);
    let mut hash = [0u8; 32];
    hash.copy_from_slice(&bytes[57..89]);
    Ok(WalRecord {
        seq,
        ts_ms: i64::from_le_bytes(bytes[16..24].try_into().expect("8 bytes")),
        kind: WalKind::from_u8(bytes[24])?,
        prev_hash,
        hash,
        payload_bytes: bytes[HEADER_LEN..].to_vec(),
    })
}

fn compute_crc(slice: &[u8]) -> u32 {
    let mut h = Crc32::new();
    h.update(slice);
    h.finalize()
}

fn truncate_file(path: &Path, len: u64) -> Result<()> {
    let f = OpenOptions::new().write(true).open(path)?;
    f.set_len(len)?;
    f.sync_data()?;
    Ok(())
}

pub fn list_segments(dir: &Path) -> Result<Vec<(u32, PathBuf)>> {
    let mut out = Vec::new();
    if !dir.exists() {
        return Ok(out);
    }
    for entry in fs::read_dir(dir)? {
        let p = entry?.path();
        if let Some(name) = p.file_name().and_then(|n| n.to_str())
            && let Some(num_str) = name
                .strip_prefix("wal-")
                .and_then(|s| s.strip_suffix(".log"))
            && let Ok(idx) = num_str.parse::<u32>()
        {
            out.push((idx, p));
        }
    }
    out.sort_by_key(|(idx, _)| *idx);
    Ok(out)
}

fn segment_path(dir: &Path, idx: u32) -> PathBuf {
    dir.join(format!("wal-{idx:06}.log"))
}

#[cfg(test)]
mod write_recovery_tests {
    use super::*;

    #[test]
    fn failed_replicated_roll_fences_writes_until_reopen() {
        let leader_dir = tempfile::tempdir().unwrap();
        let replica_dir = tempfile::tempdir().unwrap();
        let (mut leader, _, _) = WalWriter::open(leader_dir.path(), FsyncPolicy::Always).unwrap();
        let (mut replica, _, _) = WalWriter::open(replica_dir.path(), FsyncPolicy::Always).unwrap();
        let records = leader
            .append_batch(vec![
                (1, WalKind::PutBlock, vec![1]),
                (2, WalKind::PutBlock, vec![2]),
            ])
            .unwrap();
        replica.segment_max_bytes = (HEADER_LEN + 1) as u64;
        let obstruction = segment_path(replica_dir.path(), 2);
        fs::create_dir(&obstruction).unwrap();
        assert!(replica.append_raw_batch(&records).is_err());
        assert_eq!(replica.head_seq, 0);
        let prefix = fs::read(segment_path(replica_dir.path(), 1)).unwrap();
        assert_eq!(prefix, encode_frame(&records[0]).unwrap());
        assert!(
            replica
                .append_raw_batch(&records)
                .unwrap_err()
                .to_string()
                .contains("reopen")
        );
        assert!(replica.flush().is_err());
        assert_eq!(
            fs::read(segment_path(replica_dir.path(), 1)).unwrap(),
            prefix
        );
        drop(replica);
        fs::remove_dir(obstruction).unwrap();
        let (mut reopened, recovered, _) =
            WalWriter::open(replica_dir.path(), FsyncPolicy::Always).unwrap();
        assert_eq!(recovered.len(), 1);
        reopened.append_raw_batch(&records[1..]).unwrap();
        assert_eq!(reopened.head_seq, 2);
        assert_eq!(reopened.head_hash, leader.head_hash);
    }
}
