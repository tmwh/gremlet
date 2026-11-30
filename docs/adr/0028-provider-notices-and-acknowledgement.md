# ADR-0028: Provider notices with a recorded acknowledgement; oh-my-pi subscription logins at the member's own risk

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: sections 3.11, 8.7, 10.4
- PRD decisions: D28, D33 (the owner, 2026-11-30)

## Context

The research found that provider terms are the hardest constraint on D11 (members use their own subscriptions). Claude Code and Codex CLI are their providers' official CLIs, but both providers point unattended automation to API keys. oh-my-pi is not any provider's official client: with an Anthropic subscription it identifies itself as Claude Code, which Anthropic prohibits and has enforced against; Google prohibits third-party use of its CLI logins; for ChatGPT plans it uses Codex CLI's client identifier. PRD v1.0 relied on "only the provider's official CLI and official login", which oh-my-pi, an MVP harness (D23), cannot satisfy. The first version of the architecture recommended API keys by default on oh-my-pi, with its Anthropic and Google subscription logins disabled. The owner decided otherwise.

## Decision

Subscription accounts are supported on all three harnesses, and Gremlet disables no login a harness offers. A subscription account cannot be signed in or scheduled until its owner has acknowledged a versioned notice for that harness and provider. For Claude Code and Codex CLI the notice shows the provider's relevant terms and recommends API keys for heavy unattended use. For oh-my-pi it is a warning that names the specific risk for that provider: oh-my-pi is not that provider's official client, and the provider may restrict or ban the account. Only the account's owner can acknowledge, as a person; no team principal and no admin can do it for them. The acknowledgement is a row the scheduler checks and an audit event written in the same transaction. A materially changed notice asks again before the next dispatch. Gremlet never extracts, stores, or relays a subscription token on any harness.

## Alternatives considered

- **API keys only on oh-my-pi.** Clean under every provider's terms; an oh-my-pi team would always cost API money. Rejected by the owner.
- **API keys by default, a ChatGPT-plan login as an opt-in, Anthropic and Google logins disabled by Gremlet.** The recommendation of the first version. Closes the riskiest paths but takes the choice away from the account's owner. Rejected by the owner.
- **Allow everything with documentation only, no acknowledgement.** A member could put an account at risk without ever seeing the risk, and nothing would show later that they had accepted it.
- **An organization-level switch that forbids these logins.** Not built: the risk is the account owner's alone, because a run uses only its responsible member's accounts (AGT-17). It can be added as a policy row if operators ask for it.
- **Replace oh-my-pi in the MVP.** Would change D23.

## Consequences

- The acknowledgement records an informed choice. It does not make the use permitted by the provider, and a provider's enforcement falls on the member's whole account, including their use of it outside Gremlet.
- The project ships a path that Anthropic and Google prohibit. A hosted Gremlet service cannot offer oh-my-pi's subscription logins, nor members' consumer logins on the other harnesses.
- The facts in each warning come from reading oh-my-pi's source at one version and the providers' pages on one day; notices are versioned and reviewed at every harness upgrade.
- oh-my-pi's Anthropic and Google logins were not exercised in the research. They are unverified until the M0 spike, which needs an account the owner is willing to expose to the risk.
- One more step before a member's first run on a subscription, on every harness.
