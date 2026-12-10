# robotics-co: Halyard Robotics

A small hardware company with every person on their own machine. Halyard Robotics designs,
builds and sells the **R1**, a tote-carrying warehouse rover: one 600 × 400 mm tote,
30 kg, 1.5 m/s, eight hours a shift. Its people work across CAD, electronics and firmware,
with a contract manufacturer, and with sales, marketing and the customers who buy the
rover. Each of them uses the channels such a company really uses: mail, Slack, GitHub pull
requests, tracker tickets, the shop and X.

The world is a [blueprint](../../ops/engineering/blueprint.md): `world.yml` and the directories beside
it. `world.json` is generated and not edited by hand:

    cargo run -p cw-blueprint --bin cw-world -- build worlds/robotics-co/world.yml

It joins the built-in internet. 9 computers, 3 services of the company's own, overlays
on 11 internet services; 13 network nodes, 4 DNS records.

## People and their machines

| Person | Role | Machine | Desktop | Applications they work in |
|---|---|---|---|---|
| Rosa Delgado (`rosa`) | CTO; hands out and reviews firmware | `rosa-mac` | macOS laptop | VS Code, browser |
| Maya Okafor (`maya`) | Mechanical engineer | `maya-ws` | Ubuntu laptop | FreeCAD |
| Dev Raman (`dev`) | Electrical engineer; reviews firmware | `dev-ws` | Ubuntu laptop | KiCad, VS Code |
| Sam Lindqvist (`sam`) | Firmware engineer | `sam-mac` | macOS laptop | VS Code, browser |
| Omar Haddad (`omar`) | Operations and purchasing | `omar-win` | Windows desktop | browser, spreadsheet |
| Nina Petrova (`nina`) | Sales lead | `nina-win` | Windows laptop | browser |
| Jo Kim (`jo`) | Marketing lead | `jo-mac` | macOS laptop | browser, photos |
| Lin Wei (`lin`) | Account manager, **Pearl River Assembly** (the contract manufacturer) | `lin-pc` | Windows desktop | browser |
| Casey Brooks (`casey`) | Operations manager, **Northgate Fulfillment** (the customer) | `casey-pc` | Windows laptop | browser |

The seven employees' machines hang off `office-core`. Lin and Casey connect from outside,
straight to the internet. They reach Gmail, Slack, the tracker and the shop. The internal
docs service refuses them because they are not on its reader lists. Each home holds that
person's working files: Maya's mechanical notes and shop tolerances, Dev's power budget,
Omar's BOM and supplier contacts, Nina's price list and pipeline, Jo's launch copy, Lin's
PO log and Casey's fleet plan.

## Channels

| Channel | Service | What is in it at boot |
|---|---|---|
| Mail | Gmail as the company's workspace (`@halyardrobotics.example`); Lin and Casey have their own domains on it | Rosa's pilot and launch plan; Lin on line capacity; Casey asking Nina for fleet pricing (`mail-1..3`) |
| Slack `halyard.slack.com` | Slack | `#general`, `#hardware`, `#firmware`, `#launch`, `#sales`, and `#pearl-river`, shared with Lin (14 messages) |
| `github.com/halyard/rover-firmware` | GitHub | C firmware (drive ramp, battery sense, status light bar), 4 commits, issues #1 #2 #3 #5 #7 (#3 the speed overshoot, #5 the cold-dock battery), PRs #4 and #6 merged |
| `tracker.halyardrobotics.example` | the company tracker (`issues`) | `OPS`; `SUP`, the supplier orders with Pearl River (SUP-1, SUP-2 shipped); `HW` |
| `docs.halyardrobotics.example` | docs (internal) | R1 spec, BOM, launch plan, "Working with Pearl River" |
| `shop.halyardrobotics.example` | the company's shop (`shop`) | R1 rover $8,950, charging dock $1,250, tote kit $340, spare battery $420; next order 5001 |
| `alibaba.com` | the internet's wholesale marketplace (`shop`, `mode: wholesale`) | Pearl River Assembly's store, run by Lin (`/seller`): three listings (board assembly, wire harness, box build). Omar's account (deliver to 94607, payment terms up to $20,000.00): his conversation with Lin, two unread messages from Quillmark Electronics, his inquiry `rfq-1` for the R1 drive harness, and order 30001 (200 boards, $2,840.00, paid and to be shipped). Omar pays the site by wire from Halyard's operating account at Northwind, with the company card (Northwind, ending 4179) or from the company wallet at paypal.com; the store is paid into Pearl River's account at Pinecrest. Six buyers whom a language model decides for (Renata Hollis of Kestrel Field Robotics, and five more in Germany, Nigeria, Japan, Brazil and the UAE) write to the store when their morning comes, in the `alibaba-trade` society (`societies/alibaba-trade.json`); each has a checking account and a card at Northwind and a wallet at paypal.com, and pays as the model decides, by any way the buyer has the means for: a wire, the card, the wallet, an online bank payment from the checking account, Apple Pay or Google Pay (Hollis and Sato carry an iPhone, Okafor and Mendes an Android phone; the card goes into the wallet at Northwind), Klarna or Afterpay (Hollis, Okafor), a SEPA transfer, Sofort or Trustly from Brandt Automation's euro account at Rheinbank, iDEAL from Gulf Logistics Robotics' at Tulpenbank, and payment terms with the site (Aisha Rahman). On EXW or FOB a buyer books one of the site's forwarders, whose people a model decides for too. The site mails Omar, Lin and Casey at their Halyard, Pearl River and Northgate addresses |
| X | `x-social` | `@HalyardRobotics` (Jo), `@rosadelgado`, `@ninasells`, `@casey_dc_ops`, `@warehousewire` |

## Procedures

`procedures/` holds eighteen verified procedures
([docs/expert-procedures.md](../../docs/expert-procedures.md)).
[`scripts/procedures/robotics_co.py`](../../scripts/procedures/robotics_co.py) writes them
through the same compilers as pro-workstation and company-2026, pointed at this world's
machines. The `fin-` procedures are written by
[`scripts/procedures/fin_procedures.py`](../../scripts/procedures/fin_procedures.py) from the
money [`scripts/procedures/fin_world.py`](../../scripts/procedures/fin_world.py) seeds: Halyard's
operating account at Northwind (routing 125000105) with July reconciled and August on the bank
but not yet matched, its books in QuickBooks (`qbo.intuit.com`), its Stripe account with three
open chargebacks the Keystone card network and Pinecrest (the cardholders' issuer) agree on,
and three ACH debits collected on the 15th that come back R01, R02 and R10 on the 17th. Edit
the scripts, not the JSON; `--check` fails if a file is stale. `b2b-alibaba-trade` is written by
`robotics_co.py b2b` from [`scripts/procedures/b2b_trade.py`](../../scripts/procedures/b2b_trade.py). The
two other `b2b-alibaba-` procedures are written by hand: each repeats, in order and by role and label, what the owner pressed in one
of the two recordings of the real alibaba.com (ops/history.md, 2026-11-23), with the address typed
where the real site opened a menu on hover or a new tab.

| Procedure | Who, on which machine | What they do | GUI actions | Tool calls |
|---|---|---|---:|---:|
| `cad-rover-motor-bracket` | Maya, `maya-ws` | FreeCAD Part Design: the R1 hub-motor bracket HR-110 (L-bracket family: 6 mm plate, fillet, bolt hole, cable hole) from its spec sheet | 118 | 1 |
| `cad-rover-battery-lid` | Maya, `maya-ws` | the battery bay lid HR-120 (enclosure-lid family: box, cavity, patterned vents) | 95 | 1 |
| `eda-rover-battery-sense` | Dev, `dev-ws` | KiCad: the battery sense divider, R1 sized from the ratio; ERC, netlist, BOM | 99 | 6 |
| `eda-rover-status-led` | Dev, `dev-ws` | KiCad: one status light bar segment, R1 from Ohm's law | 106 | 6 |
| `swe-rover-speed-clamp` | Rosa → Sam or Dev → the other or Rosa | Rosa posts #3 in `#firmware`; the engineer clones in VS Code, branches, clamps `motor_step()`, adds `tests/test_motor.c`, commits, pushes, opens the PR and posts it; the reviewer approves and merges from the Slack link | 98 | 27 |
| `swe-rover-low-battery` | same team | #5: `LOW_BATT_MV` raised in `include/config.h` and a 1.2.0 entry in `CHANGELOG.md` | 102 | 27 |
| `ops-rover-supplier-po` | Omar, `omar-win`; Lin, `lin-pc` | Omar raises PO HR-PB*n* for a BOM line in `SUP` and mails Lin the ticket; Lin confirms the ship date on it, takes it, and replies | 51 | 19 |
| `mkt-rover-launch` | Jo, `jo-mac` | the launch post from `@HalyardRobotics` on X, then a note in `#launch` | 14 | 6 |
| `sales-rover-fleet-order` | Nina, `nina-win`; Casey, `casey-pc` | Nina answers Casey's mail with a fleet quote (one dock per two rovers); Casey buys exactly that in the shop and replies with the order | 44 | 13 |
| `fin-month-end-close` | Omar, `omar-win` | QuickBooks: pull Northwind's feed, match or book August's eleven bank lines, reconcile to the statement, post depreciation and a utilities accrual, close August | 128 | 63 |
| `fin-payroll-run` | Omar, `omar-win`; Rosa, `rosa-mac` | the 16-30 September payroll with the hourly staff's hours; Rosa approves and the direct deposits go to Northwind as one ACH file | 26 | 10 |
| `fin-chargeback-response` | Nina, `nina-win` | answers a Stripe chargeback (13.1, 13.3 or 12.6) with the evidence its reason calls for | 14 | 5 |
| `fin-ach-return` | Omar, `omar-win` | books an R01, R02 or R10 ACH return from the bank feed, with the returned-item fee where due, and mails the customer | 28 | 12 |
| `fin-invoice-ach` | Nina, `nina-win`; Casey, `casey-pc`; Omar, `omar-win` | Nina invoices Northgate (QuickBooks mails it from her Gmail); Casey pays it by ACH from Pinecrest with the invoice number in the memo; a day of world time later the entry has settled and Omar matches the deposit from the bank feed | 72 | 27 |
| `fin-bill-approval` | Omar, `omar-win`; Rosa, `rosa-mac` | Omar enters Pearl River's bill, Rosa approves it (the preparer cannot), Omar pays it by ACH | 32 | 13 |
| `b2b-alibaba-find-manufacturer` | Omar, `omar-win` | alibaba.com: the search box, the Manufacturers tab, four capability filters, the LED Driver search, the trending samples, the dropshipping section and how it works, the full category list; then Brightquay Lighting saved as a favorite supplier | 42 | 2 |
| `b2b-alibaba-messenger` | Omar, `omar-win` | the alibaba.com messenger: the AI Mode notice, the conversation with Pearl River Assembly, "Test message" sent and recalled, the Quillmark conversation; then Orders, back to sourcing, a category, the rating rules, coupons and credit, all transactions, dropshipping (1–30 orders a month, listed directly in store admin, close), the six logistics tabs, more services and product inspection | 44 | 8 |
| `b2b-alibaba-trade` | Omar, `omar-win`; Lin, `lin-pc` | a whole trade on alibaba.com: a request for quotation, Lin's quote, a second store's quote that the world's owner writes (Quillmark, nobody's desk here), the two compared and a sample ordered from the lower total, paid by card, shipped and received; the order Lin drafts and Omar confirms, the initial payment by wire from Northwind to the account the payment page names, production, air shipment, the duties from the PayPal wallet, receipt, the balance by card, the payout to Pearl River's bank, a review and a repeat order Lin confirms; 22 days of world time pass in its waits | 209 | 101 |
| **All eighteen** | | | **1,322** | **346** |

The counts are measured with `scripts/procedures/debug.py` at 1280×800. They are the same
for every seed, because the seed changes values (part numbers, dimensions, quantities,
who reviews), not the gestures. Each procedure verifies on seeds 1-3, on screen and
through tools. The two firmware procedures verify on seeds 1-6, which covers all four
engineer and reviewer pairs. `CW_PROCEDURE_FILTER=rover cargo test -p computerworld
--features render --test procedures` holds them to the suite's four properties. Those
are: they verify both ways; doing nothing fails; leaving out any phase that writes state
fails; and the recorded actions replay to the same hash.

Each procedure is written against the world as it boots, so each stands alone: Gmail's
next mail is `mail-4`, X's next post `p-1201`, the shop's next order 5001, the
repository's next PR #8.

## The organisation: `societies/rover-launch.json`

A society spec in the schema of
[research/notes/swarm-coordination-survey.md](../../research/notes/swarm-coordination-survey.md#a-schema-sketch),
compiled by `scripts/society/schema.py` and run by `scripts/society/runner.py`.

- **`orgs`**: Halyard (units leadership, hardware, firmware, operations, sales and
  marketing; everyone reports to Rosa), Pearl River Assembly (Lin) and Northgate
  Fulfillment (Casey). The `channels` are the Slack channels, the mail domain, the
  tracker projects, the docs, the X account and the shop above, each with its members.
  `repos` is `halyard/rover-firmware`.
- **`people`**: the nine people. Each has their machine (`devices: [{machine, existing:
  true}]`), their accounts on every service, a persona (title, goal, backstory, what
  they know), a policy, and `work`, which binds the procedures above to them:
  - `as` is the role they play;
  - `with` names the others in a team procedure, and `joins` marks the side of one that
    someone else starts;
  - `overrides` pins the seed's choices (who reviews);
  - `at: {round}`, or `on`, is the trigger. `on` is a service event (a Slack mention, a
    mail from someone) or another procedure verified (Omar's PO waits for Maya's
    bracket; Jo's launch waits for the speed clamp to merge).
  The engineers, Omar, Nina and Lin are `procedure` people: their verified procedures are
  the company's scripted work. Jo and Casey are `llm` people (DeepSeek): Jo answers
  replies to the launch post, and Casey decides on Nina's quote.
- **`populations`**: twelve warehouse buyers on iOS and Android phones with X and the
  shop, sampled by role, aisle width, budget and temperament, played by DeepSeek. They
  follow each other (Watts-Strogatz), `@HalyardRobotics` (p 0.5), `@warehousewire`
  (p 0.8) and Casey (p 0.3).
- **`exogenous`**: at round 5, `@warehousewire` posts about the R1.
- **`outcomes.preregistered`**: shop orders placed, orders by buyers, firmware PRs
  merged, Pearl River POs confirmed, replies to the launch post.
- **`interventions`**: a matched fork at round 4. The `reference-customer` arm appends to
  every buyer the rule that a peer's success story raises their trust; `control` does
  not.

### Running it

The [society runner](../../docs/societies.md) runs the spec as it is.
[`scripts/procedures/robotics_co_society.py`](../../scripts/procedures/robotics_co_society.py)
runs its rounds in one world and prints each work item. Each named person gets a
session on their existing machine. Each `work` item runs when its trigger fires: due
rounds first, then events (a message in a mailbox, a procedure verifying), in spec
order. A team procedure runs with one session per role, and everyone in an item first
closes the windows their last one left open. Measured on seed 1 at 1280×800:

| Round | Procedure | People | Verified in the shared world | GUI actions |
|---:|---|---|---|---:|
| 0 | `cad-rover-motor-bracket` | maya | yes | 118 |
| 0 | `eda-rover-battery-sense` | dev | yes | 99 |
| 0 | `ops-rover-supplier-po` (the bracket verified) | lin, omar | yes | 51 |
| 0 | `sales-rover-fleet-order` (Casey's mail to Nina) | casey, nina | yes | 44 |
| 1 | `cad-rover-battery-lid` | maya | yes | 95 |
| 1 | `eda-rover-status-led` | dev | yes | 106 |
| 2 | `swe-rover-speed-clamp` | dev, rosa, sam | yes | 102 |
| 2 | `mkt-rover-launch` (the speed clamp verified) | jo | yes | 14 |
| 3 | `swe-rover-low-battery` | dev, rosa, sam | yes | 106 |

That is 735 actions, all nine verified, and the outcomes go from orders 0 → 1, firmware
PRs merged 2 → 4 and POs confirmed 0 → 1. Two runs end on the same state hash. `--mode
tool` does the same work in 110 tool calls, also nine of nine. The procedures name what
they make by capturing it (docs/expert-procedures.md, "Shared worlds"): the PO's ticket
and mails, the fleet order's quote, order and reply, each pull request by its branch.
Before they did, the fleet order's reply named `mail-4`, which the PO had already taken,
and the low-battery reviewer followed PR #8, the speed clamp's: 7 of 9 verified. Without
the window reset, the battery lid stops in FreeCAD and the status LED fails its checks.
`--llm` lets the language-model people act in the same rounds, with every response
journalled.

Before the runner did this natively, a harness ran the work in a hand-written order
(the fleet order before the PO, so the PO was the one that lost `mail-4`; 715 actions),
then handed over to the runner for language-model rounds. Measured that way with six
rounds (DeepSeek, from 08:00 to 14:00 on the spec's clock), the
language-model people made 176 decisions. Thirteen people acted: Casey 30, Jo 10, and
11 of the 12 buyers, 6 to 24 each. Four buyers posted on X asking about fleet pricing
and aisle widths, and several opened the R1's page in the shop. None ordered, so
`buyer-orders` stayed 0 and `buyers-act` went from 0 to 4. Replaying the same command
with `--offline`, which answers only from the journal, ends on the identical state hash.
The spec sets `network.hub: office-core`, because the compiler links new devices to a
hub and defaults it to company-2026's `app-server`. Without it, the buyers' phones had no
network and X never loaded.

Two engine-side gaps limit what a chained run can verify. Overriding a record parameter by
its id (`{"team": "sam-dev"}`) changes only the id, so the spec overrides each field.
Procedure checks name absolute ids allocated at boot (`mail-4`, `pull/8`), so a procedure
that comes second to an id does its work but fails the checks that name it. Checks
relative to the state at staging time would fix that.
