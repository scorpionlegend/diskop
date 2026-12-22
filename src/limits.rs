//! Configurable resource limits.
//!
//! Parsing untrusted images requires hard bounds on memory, recursion,
//! metadata size, and backing-image chains. Limits have conservative
//! defaults and can be tightened by callers.
