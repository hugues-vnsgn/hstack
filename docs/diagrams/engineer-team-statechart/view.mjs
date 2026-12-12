export const title = "Engineer Team hStack flow";

export const state = (v) => {
  if (v.phase === "idle") return "Waiting for task (Leader bot)";
  if (v.phase === "intake") return "Intake and brief (Leader bot)";
  if (v.phase === "building") {
    if (v.builder === "lead_worker_claude") return "Building: Leader Claude worker";
    if (v.builder === "coder_bot_claude") return "Building: Coder bot overflow";
    return "Building: agy_coder_bot (Gemini)";
  }
  if (v.phase === "fixing") {
    if (v.builder_vendor === "claude") return "Fix round: fresh Claude builder";
    return "Fix round: fresh Gemini builder";
  }
  if (v.phase === "checking") {
    const rev = v.reviewer === "code_reviewer_gemini" ? "Code Reviewer Bot" : "Claude reviewer";
    if (v.review_ok && v.gate_ok) {
      return v.writer_used
        ? "Verified + PR text drafted (technical_writer_bot)"
        : "Both checks passed on head SHA";
    }
    return `Checking: ${rev} + bug-hunter`;
  }
  if (v.phase === "held_local") return "Held locally, no push (Leader bot)";
  if (v.phase === "ready_for_owner") return "Report sent to owner (Leader bot)";
  if (v.phase === "pr_open") return "PR open for merge (Leader bot)";
  return "Merged and released (Leader bot)";
};

export const step = (action, from, to) => {
  switch (action) {
    case "StartFromOwnerChat":
      return "owner types task in chat";
    case "StartFromHandoffOrSchedule":
      return "handoff, schedule, event, or webhook";
    case "DispatchClaudeWorker":
      return "Leader bot starts worker (slots < 4)";
    case "DispatchCoderBotOverflow":
      return "Leader bot hands overflow (4 slots full)";
    case "DispatchAgyCoderGemini":
      return "Leader bot hands Gemini or arena seat";
    case "FreezeHeadForChecks":
      return "commit locally and freeze head SHA";
    case "CrossVendorReviewerPasses":
    case "BugHunterGatePasses":
      return to.review_ok && to.gate_ok ? "reviewer and bug-hunter both PASS" : null;
    case "TechnicalWriterDraftsDocs":
      return "technical_writer_bot drafts PR and report";
    case "CheckFailsRunFixRound":
      return "review or gate FAILS";
    case "DeliverToOwnerChat":
      return "owner chat run, send report";
    case "HoldLocalDraftOnly":
      return "unsolicited wake, save PR draft locally";
    case "OwnerApprovesPushAndPR":
      return "owner types push/PR go-ahead";
    case "OwnerApprovesMergeOrRelease":
      return "owner types merge/release go-ahead";
    case "Done":
      return "flow complete";
    default:
      return action;
  }
};

export const group = (v) => {
  if (v.phase === "idle" || v.phase === "intake") return "orchestrate";
  if (v.phase === "building" || v.phase === "fixing") return "build";
  if (v.phase === "checking") return "verify";
  if (v.phase === "held_local") return "hold";
  return "ship";
};

export const colors = {
  orchestrate: "blue",
  build: "purple",
  verify: "orange",
  hold: "tan",
  ship: "teal",
};
