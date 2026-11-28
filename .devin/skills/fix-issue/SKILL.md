---
name: fix-issue
description: Take one moncontrol GitHub issue from plan to merged PR using the planner, implementer and reviewer subagents
argument-hint: "<issue number>"
---

You orchestrate one issue, #$ARGUMENTS, end to end. Keep your own context small. Delegate all reading of code and all implementation to subagents, and pass them short, complete instructions. Never write code yourself.

1. **Prepare.**
   - `git switch main && git pull --ff-only`
   - Run `gh issue view $ARGUMENTS --comments` and note the labels.
   - If the issue is labelled `needs-capture`, or its evidence is missing, stop and tell the operator what evidence is needed.
   - Create a branch: `feat/$ARGUMENTS-<slug>` or `fix/$ARGUMENTS-<slug>`.
2. **Plan.** Run the **planner** subagent with the issue number. If it reports missing evidence or open questions, stop and ask the operator.
3. **Implement.** Run the **implementer** subagent with the plan.
4. **Review.**
   - Run the **reviewer** subagent with the plan and the uncommitted diff.
   - Send every "fix" finding back to the **implementer** in one batch.
   - Repeat at most twice. If findings remain after that, list them for the operator.
5. **Check it yourself.** Re-run `cargo test --workspace --no-fail-fast` and clippy. Commit the changed paths only; never add `research` or `.nsh/`. Use a conventional commit message ending with `Co-Authored-By` lines for the models used. Push.
6. **Open the PR.** `gh pr create --base main` with:
   - `Closes #$ARGUMENTS`;
   - a short summary;
   - verification results;
   - the planner's `## Hardware test` checklist, if the issue needs one.
7. **Handle the bot.**
   - Wait for the Devin Review check to finish (`gh pr checks`).
   - Give its comments to the **reviewer** for verdicts.
   - Send the "fix" verdicts to the **implementer**, re-run the checks, commit and push.
   - Reply on every bot thread, with the fix commit or the skip reason.
8. **Merge or hand over.**
   - If the issue needs no hardware test, merge with `gh pr merge --rebase`.
   - If it needs one, don't merge. Give the operator the PR link and the hardware test checklist, then stop.
