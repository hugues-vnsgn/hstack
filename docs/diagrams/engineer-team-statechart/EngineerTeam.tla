---- MODULE EngineerTeam ----
EXTENDS Naturals

VARIABLES
  phase,
  trigger,
  builder,
  builder_vendor,
  reviewer,
  reviewer_vendor,
  review_ok,
  gate_ok,
  writer_used,
  owner_ship_go,
  owner_merge_go,
  fix_rounds

vars == <<phase, trigger, builder, builder_vendor, reviewer, reviewer_vendor,
          review_ok, gate_ok, writer_used, owner_ship_go, owner_merge_go, fix_rounds>>

Phases == {"idle", "intake", "building", "checking", "fixing",
           "ready_for_owner", "pr_open", "merged", "held_local"}
Triggers == {"none", "owner_chat", "unsolicited"}
Builders == {"none", "lead_worker_claude", "coder_bot_claude", "agy_coder_gemini"}
Vendors == {"none", "claude", "gemini"}
Reviewers == {"none", "code_reviewer_gemini", "claude_reviewer"}

Init ==
  /\ phase = "idle"
  /\ trigger = "none"
  /\ builder = "none"
  /\ builder_vendor = "none"
  /\ reviewer = "none"
  /\ reviewer_vendor = "none"
  /\ review_ok = FALSE
  /\ gate_ok = FALSE
  /\ writer_used = FALSE
  /\ owner_ship_go = FALSE
  /\ owner_merge_go = FALSE
  /\ fix_rounds = 0

StartFromOwnerChat ==
  /\ phase = "idle"
  /\ phase' = "intake"
  /\ trigger' = "owner_chat"
  /\ UNCHANGED <<builder, builder_vendor, reviewer, reviewer_vendor,
                 review_ok, gate_ok, writer_used, owner_ship_go, owner_merge_go, fix_rounds>>

StartFromHandoffOrSchedule ==
  /\ phase = "idle"
  /\ phase' = "intake"
  /\ trigger' = "unsolicited"
  /\ UNCHANGED <<builder, builder_vendor, reviewer, reviewer_vendor,
                 review_ok, gate_ok, writer_used, owner_ship_go, owner_merge_go, fix_rounds>>

DispatchClaudeWorker ==
  /\ phase = "intake"
  /\ phase' = "building"
  /\ builder' = "lead_worker_claude"
  /\ builder_vendor' = "claude"
  /\ UNCHANGED <<trigger, reviewer, reviewer_vendor,
                 review_ok, gate_ok, writer_used, owner_ship_go, owner_merge_go, fix_rounds>>

DispatchCoderBotOverflow ==
  /\ phase = "intake"
  /\ phase' = "building"
  /\ builder' = "coder_bot_claude"
  /\ builder_vendor' = "claude"
  /\ UNCHANGED <<trigger, reviewer, reviewer_vendor,
                 review_ok, gate_ok, writer_used, owner_ship_go, owner_merge_go, fix_rounds>>

DispatchAgyCoderGemini ==
  /\ phase = "intake"
  /\ phase' = "building"
  /\ builder' = "agy_coder_gemini"
  /\ builder_vendor' = "gemini"
  /\ UNCHANGED <<trigger, reviewer, reviewer_vendor,
                 review_ok, gate_ok, writer_used, owner_ship_go, owner_merge_go, fix_rounds>>

FreezeHeadForChecks ==
  /\ phase \in {"building", "fixing"}
  /\ phase' = "checking"
  /\ reviewer' = IF builder_vendor = "claude" THEN "code_reviewer_gemini" ELSE "claude_reviewer"
  /\ reviewer_vendor' = IF builder_vendor = "claude" THEN "gemini" ELSE "claude"
  /\ review_ok' = FALSE
  /\ gate_ok' = FALSE
  /\ UNCHANGED <<trigger, builder, builder_vendor, writer_used,
                 owner_ship_go, owner_merge_go, fix_rounds>>

CrossVendorReviewerPasses ==
  /\ phase = "checking"
  /\ ~review_ok
  /\ reviewer_vendor # builder_vendor
  /\ review_ok' = TRUE
  /\ UNCHANGED <<phase, trigger, builder, builder_vendor, reviewer, reviewer_vendor,
                 gate_ok, writer_used, owner_ship_go, owner_merge_go, fix_rounds>>

BugHunterGatePasses ==
  /\ phase = "checking"
  /\ ~gate_ok
  /\ gate_ok' = TRUE
  /\ UNCHANGED <<phase, trigger, builder, builder_vendor, reviewer, reviewer_vendor,
                 review_ok, writer_used, owner_ship_go, owner_merge_go, fix_rounds>>

TechnicalWriterDraftsDocs ==
  /\ phase = "checking"
  /\ review_ok /\ gate_ok
  /\ ~writer_used
  /\ writer_used' = TRUE
  /\ UNCHANGED <<phase, trigger, builder, builder_vendor, reviewer, reviewer_vendor,
                 review_ok, gate_ok, owner_ship_go, owner_merge_go, fix_rounds>>

CheckFailsRunFixRound ==
  /\ phase = "checking"
  /\ ~(review_ok /\ gate_ok)
  /\ fix_rounds < 1
  /\ phase' = "fixing"
  /\ fix_rounds' = fix_rounds + 1
  /\ review_ok' = FALSE
  /\ gate_ok' = FALSE
  /\ UNCHANGED <<trigger, builder, builder_vendor, reviewer, reviewer_vendor,
                 writer_used, owner_ship_go, owner_merge_go>>

DeliverToOwnerChat ==
  /\ phase = "checking"
  /\ review_ok /\ gate_ok
  /\ trigger = "owner_chat"
  /\ phase' = "ready_for_owner"
  /\ UNCHANGED <<trigger, builder, builder_vendor, reviewer, reviewer_vendor,
                 review_ok, gate_ok, writer_used, owner_ship_go, owner_merge_go, fix_rounds>>

HoldLocalDraftOnly ==
  /\ phase = "checking"
  /\ review_ok /\ gate_ok
  /\ trigger = "unsolicited"
  /\ phase' = "held_local"
  /\ UNCHANGED <<trigger, builder, builder_vendor, reviewer, reviewer_vendor,
                 review_ok, gate_ok, writer_used, owner_ship_go, owner_merge_go, fix_rounds>>

OwnerApprovesPushAndPR ==
  /\ phase = "ready_for_owner"
  /\ trigger = "owner_chat"
  /\ review_ok /\ gate_ok
  /\ owner_ship_go' = TRUE
  /\ phase' = "pr_open"
  /\ UNCHANGED <<trigger, builder, builder_vendor, reviewer, reviewer_vendor,
                 review_ok, gate_ok, writer_used, owner_merge_go, fix_rounds>>

OwnerApprovesMergeOrRelease ==
  /\ phase = "pr_open"
  /\ trigger = "owner_chat"
  /\ review_ok /\ gate_ok
  /\ owner_ship_go
  /\ owner_merge_go' = TRUE
  /\ phase' = "merged"
  /\ UNCHANGED <<trigger, builder, builder_vendor, reviewer, reviewer_vendor,
                 review_ok, gate_ok, writer_used, owner_ship_go, fix_rounds>>

Done ==
  /\ phase \in {"merged", "held_local"}
  /\ UNCHANGED vars

Next ==
  \/ StartFromOwnerChat
  \/ StartFromHandoffOrSchedule
  \/ DispatchClaudeWorker
  \/ DispatchCoderBotOverflow
  \/ DispatchAgyCoderGemini
  \/ FreezeHeadForChecks
  \/ CrossVendorReviewerPasses
  \/ BugHunterGatePasses
  \/ TechnicalWriterDraftsDocs
  \/ CheckFailsRunFixRound
  \/ DeliverToOwnerChat
  \/ HoldLocalDraftOnly
  \/ OwnerApprovesPushAndPR
  \/ OwnerApprovesMergeOrRelease
  \/ Done

TypeOK ==
  /\ phase \in Phases
  /\ trigger \in Triggers
  /\ builder \in Builders
  /\ builder_vendor \in Vendors
  /\ reviewer \in Reviewers
  /\ reviewer_vendor \in Vendors
  /\ review_ok \in BOOLEAN
  /\ gate_ok \in BOOLEAN
  /\ writer_used \in BOOLEAN
  /\ owner_ship_go \in BOOLEAN
  /\ owner_merge_go \in BOOLEAN
  /\ fix_rounds \in 0..1

NoSameVendorReview ==
  review_ok => (reviewer_vendor # builder_vendor /\ reviewer_vendor # "none")

NoDeliveryBeforeBothChecks ==
  phase \in {"ready_for_owner", "pr_open", "merged", "held_local"} => (review_ok /\ gate_ok)

NoPublishFromUnsolicitedTrigger ==
  trigger = "unsolicited" => phase \notin {"pr_open", "merged"}

NoMergeWithoutTypedGoAhead ==
  phase = "merged" => (trigger = "owner_chat" /\ owner_ship_go /\ owner_merge_go /\ review_ok /\ gate_ok)

====
