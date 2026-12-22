//! Partition-table parsing.
//!
//! Supports MBR (including extended partitions), GPT (primary and backup
//! headers), and protective MBR handling. Parsers operate on a byte source
//! and return a shared partition model; malformed tables produce errors
//! rather than panics.
