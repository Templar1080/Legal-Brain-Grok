//! The Legal Brain engine.
//!
//! * [`catalog`] — the seven specialist agents: identity, mission, inputs,
//!   outputs, tools, limits and routing keywords.
//! * [`scope`] — the legal-work gate. Legal Brain is a legal system: a request
//!   to write a marketing email, a poem or a cover letter is refused with an
//!   explanation, before any model call is spent on it.
//! * [`llm`] — the OpenAI-compatible model client (streaming, bounded,
//!   with usage accounting).
//! * [`models`] — the free/standard/premium model pool: cheap models for cheap
//!   work, escalation when a tier fails.
//! * [`knowledge`] — a small local corpus index (BM25 over markdown/text
//!   files) so agents can cite real documents instead of inventing sources.
//! * [`orchestrator`] — the master router: classify, plan, run agents in
//!   waves, synthesise, stream live snapshots, enforce quotas and timeouts.

pub mod agents;
pub mod catalog;
pub mod conflict;
pub mod doctools;
pub mod freeapi;
pub mod identity;
pub mod knowledge;
pub mod matter;
pub mod llm;
pub mod models;
pub mod privacy;
pub mod publish;
pub mod orchestrator;
pub mod scope;
pub mod secrets;
pub mod verify;
pub mod watchlist;

pub use catalog::{AgentSpec, AGENTS};
pub use orchestrator::{DispatchRequest, EngineError, ExecutionEvent, Orchestrator};
