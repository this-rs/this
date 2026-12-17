# Opt-in pre-action simulation and scoped experience

This is a native witness, not a default model tool or an Atelier, This Game,
PO or lab deployment. The real generator is a deterministic search over a
bounded virtual port-contention problem (up to 6 jobs); it is not the organic
MG2 generator. The original Rust prototype was co-developed for this witness
(source SHA-256 c86e958fc893a24b752fef9eef41ca39c13cfdffdd6c9921389d85e4e55a03d2
before formatting and workspace dependency alignment). Both timetable forecasts
and the independent tick observer run on the same virtual inputs.

An opted-in host creates an authenticated ExperienceScope with a specific
principal, workspace, project and purpose. It admits a host event with the
existing WakeLedger, records dispatch as Replay::Never, and constructs
PortTrialTool on the inert engine's optional harness feature. The tool has no
model-supplied arguments, and is not included in any default runtime catalog.
Recovery admission and Harness::resume drive the actual tool call. Use a
separate experimental conversation, never a broad shared game-memory scope.

The journal first runs the pure generator; abstention creates no experience.
Before the action, its POSIX CAS reserves the forecast (state Armed). Another
caller cannot reserve it. The native tick observer measures its selected plan,
and only a confirmed observation advances the journal to Lived in a second
CAS. A receipt contains only numeric measurements, a verdict and digests.
It is eligible evidence only when prediction and observation agree; eligibility
does not propose, approve or mutate a policy. The sealed observation digest
also covers the generator's more detailed measured result. A separate recalled
experience inventory is intentionally not exposed to the model.

The virtual effect and POSIX update are not one transaction. If a process
stops between them, the record is Armed, not lived, and no retry is automatic,
even if the wake entry later expires. A write-declared Tool refusal with no
virtual effect currently leaves native Recovery InFlight/UnconfirmedEffects;
the test preserves that stop instead of turning refusal into a success. No
automatic reconciliation is introduced. Recovery's own transcript is separate
from the journal; this witness uses only synthetic text and arguments.

The executable Obrain witness projects only these persisted typed receipts
into a new local Obrain database per scope, using fixed parameterized GQL.
Multiple new CLI processes re-open the file to check persistence and repeating
projection is idempotent on this single-writer fixture. Projected data is
secondary; POSIX journal and Obrain have no shared atomic commit. The directory
and path resolution belong to the trusted host; this is not Obrain server IAM
or permission for any caller with filesystem access. Nothing calls a service
or accesses existing Obrain stores.

Reproduce the native gate:
    
    cargo test -p this-rs --features harness-recovery --test pre_action_native

The local Obrain witness is explicitly opt-in:

    THIS_PRE_ACTION_OBRAIN_BIN=/absolute/path/to/obrain cargo test -p this-rs --features harness-recovery --test pre_action_native lived_experience_projects_into_disposable_real_obrain -- --ignored

Run engine tests separately:

    cargo test -p this-inert-generator --features harness
