# Escalation: moving a ticket to a stronger model

A small model does the work; PRISM, not the model, decides when a stronger one is needed, and you approve it.
Every setting is in `prism.config.toml` (the commented block at the end of the template).

## Ladders

A ladder is a list of models, cheapest first (`harness:model`, or just a model). Claude has a default:
`claude-haiku`, `claude-sonnet`, `claude-opus`. Other harnesses have a ladder only if you write one:
`[ladders]` per harness, or `[roles.<role>].ladder` for one role (it replaces `[ladders]`).

PRISM uses only the rungs it can use. A rung is dropped when its model is denied or not allowed in `[models]`,
not in the harness's model list, or its harness is not installed. A cloud rung after a local one is dropped
unless `[escalation] allow_cloud_from_local = true`. With a spending cap, a cloud rung with no known price
is dropped. A ladder with no usable rung above the current one never promotes. `prism doctor` and `prism validate`
show what is left.

## Triggers

Checked after a step ends. Each is decided from run state alone, never by asking the model.

- **T1** a reviewer reports a weakened or stubbed test.
- **T2** a review step ended twice without a valid signal.
- **T3** the implementer reports the same gate failure in consecutive rework rounds.
- **T4** the planner keeps being needed (3 interventions or 2 rejected plans).
- **T5** `start_above`: step kinds known to be too hard for rung 1 start on rung 2 (`integration:implement` and
  `skeleton:implement` by default).
- **T6** a local model crashed or timed out twice.

Never: environment failures, scope escalations, usage limits, an unavailable provider, human gates and decisions,
or a single review rejection. `[escalation] max_promotions_per_ticket` (default 1) caps T1-T4 and T6 per ticket;
`enabled = false` turns it all off.

## Approval

T1-T4 and T6 never switch the model by themselves. The ticket waits and a **"Promote to <model>?"** card appears
in Needs you: the reason, and what one more pass on that model is estimated to cost against what is left of the
run's cap. Other tickets carry on.

- **Approve**: the step runs again on the stronger model in a fresh session, and the rest of the ticket stays there.
- **Decline**: the ticket takes its normal path, and that trigger does not ask again for this ticket.

From the command line: `prism ticket resolve <id> --note approve` or `--note decline`. If an approved model has
since disappeared, PRISM says so on the board and takes the Decline path.

T5 is the plan, not a promotion: no card, and it does not count toward the cap.

## The anti-spiral card

If the same step fails as many times in a row as its round limit (the state's `max_rounds`, else
`[runner].max_qa_rounds`, default 3), PRISM stops it and raises a card instead of starting another round. It
lists each failure with its gate, exit code and log. You retry (a note for the agent is optional), edit the
ticket, or stop and take it over. The planner never answers this card.
`prism ticket resolve <id> --note "<note>"` retries; `--note stop` takes it over.

## Logs

Every agent run saves its full output under `.prism/state/logs/<ticket>/`. The ticket's Details and the cards
list the runs with an **Open log** button. In a terminal, `prism status <ticket>` lists each run (step, round,
model, result) with the path of its log.
