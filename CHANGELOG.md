# Changelog

All notable changes to RMM are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and releases are numbered
[SemVer](https://semver.org/)-style: the git tag (`v0.2.0`) is the version agents report and
update to; see [docs/RELEASING.md](docs/RELEASING.md). Builds from `main` between tags are
pre-releases of the next patch (`0.2.1-dev.57` after `v0.2.0`).

Database migrations only go forward. Each release lists the newest migration it carries; to go
back, restore the backup taken before the upgrade (see
[docs/OPERATOR.md](docs/OPERATOR.md#upgrades)).

## [Unreleased]

Migrations `0036` to `0059` are new (there is no `0025`).

### Added

- **Identity management.** A client's Active Directory (through our agent on one of its domain
  controllers, capability `identity_ad`) and Entra ID tenant (through Graph, with an app
  registration in the customer's tenant whose secret is sealed) on a new Users tab: users and
  groups synced on a schedule (AD deltas by `uSNChanged`, a full sync daily), matched to contacts
  by email, with filters for locked, disabled, stale, no-MFA and privileged accounts. Unlock,
  reset the password (generated or typed; shown once and stored nowhere, or saved in the vault as
  a managed item), disable and enable, remove from groups and revoke sessions, audited as
  `identity.*`. New permissions `identity.read` and `identity.manage` (technicians by default);
  actions need two-factor authentication, privileged accounts an admin; RID 500 and 502 are never
  touched; accounts synced from AD are changed in AD. AD operations use dedicated agent messages,
  never script jobs. Ticket templates with checklists (seeded "New starter" and "Leaver") whose
  items can run those actions on the ticket's directory user, each noted on the timeline.
  Migrations `0049`, `0050`. See [docs/design/identity.md](docs/design/identity.md).
- **Intune devices, read-only.** With the extra Graph permission, a client's Entra connection
  also reads its Intune managed devices: a Mobile and Intune tab with compliance, encryption,
  last check-in, user, the matched agent (by host name) and the gaps both ways; public API
  `listMdmDevices`. Nothing is sent to Intune. Migration `0051`. See
  [docs/design/mdm.md](docs/design/mdm.md).
- **End-user tray app.** `rmm-agent tray` runs as the signed-in user: a notification-area icon
  on Windows (started by an `HKLM\…\Run` value the MSI and `rmm-agent install` write) with
  "Request help", the branded contact card and configurable links; on Linux a "Request help"
  launcher (zenity or kdialog) and an autostart entry for prompts, both in the deb and rpm. A
  request (subject, description, optional screenshot taken before the form opens) becomes a
  ticket for the device's client with source `agent` ("From device"), the device linked, the
  screenshot attached and a context note (OS, uptime, user, addresses, open alerts); requests
  made offline are kept (up to three) and sent once on reconnect. Five an hour per user, twenty
  a day per device. Consent prompts and a "technician connected" notice go through the tray when
  one is connected for the session. New policy module `tray`; Settings → Service desk chooses
  the board (`tray_board_id`). The service's socket (`/run/rmm-agent/tray.sock`, or the named
  pipe `\\.\pipe\rmm-agent-tray`) accepts nothing privileged. Agent capability `tray`; older
  agents are unaffected. Migration `0052`. See [docs/design/tray.md](docs/design/tray.md).
- **Script parameters.** Saved scripts declare typed parameters (text, number, yes/no, choice,
  secret) that the run dialog, schedules and automations fill in; each reaches the script as the
  environment variable `RMM_PARAM_<NAME>` (the script text is never rewritten). Text values may
  use `{{agent.hostname}}`, `{{client.name}}`, `{{site.name}}`, `{{field.<name>}}` and more,
  expanded per device; every job also gets `RMM_AGENT_*`, `RMM_CLIENT_*`, `RMM_SITE_*` and
  `RMM_JOB_ID`. Secrets are never shown or kept after the job runs, and policies take them from
  the client's vault. Needs agents of this release (older ones end such jobs as `error`). See
  [docs/design/script-params.md](docs/design/script-params.md).
- **Managed vault items.** The server can keep credentials of its own in a client's vault
  (`vault::put_managed`, for the coming disk encryption escrow and local admin rotation),
  shown with a "Managed" badge and filter; their password and username can't be edited by hand.
  See [docs/design/vault-managed.md](docs/design/vault-managed.md).
- **Disk encryption and recovery-key escrow** (migration `0038`): every agent reports BitLocker,
  FileVault or LUKS state per fixed volume, and its TPM. BitLocker recovery passwords are pulled
  into the client's vault as managed credentials (optionally adding one where a volume has none),
  and can be rotated from the device's Inventory tab. A `disk_encryption` alert kind (unencrypted,
  suspended past a grace period, key not escrowed), Security → Disk encryption, an Encryption
  column and filter on Devices, and a QBR block. Public API `listDiskEncryption`,
  `getAgentDiskEncryption`. See [docs/design/disk-encryption.md](docs/design/disk-encryption.md).
- **Local admin password rotation** (migration `0039`): one managed local administrator account
  per Windows or Linux device, created if asked, its password generated by the server and stored
  in the client's vault before the device sets it; rotated on a schedule, after a reveal and on
  demand. A failed rotation never locks anyone out (the previous password stays in the history).
  Off until a policy set turns it on; a `local_admin` alert kind. See
  [docs/design/local-admin.md](docs/design/local-admin.md).
- **White-labelling** ([design](docs/design/branding.md), migration `0044`): Settings → Branding sets the product name, light and dark logos, a square icon, an accent colour (checked for 4.5:1 contrast in both themes), a support contact card, and the email sender name and footer. A client can override any of it for its own people (portal, mail to its contacts, its PDFs and packages, the consent prompt on its devices). Branded MSI `ProductName` and icon, package file names and descriptions, the Windows service display name, and the QBR and invoice PDF header logo. A "Licence and source" link (`RMM_SOURCE_URL`) is always shown.
- **Wake-on-LAN.** Wake an offline device from its page, or many from the agents list, through
  another online agent at its site (the site's designated network agent first, else one on the
  same subnet). A patch policy can wake devices up to an hour before their install window
  (`wake_before_minutes`), at most once in 12 hours. `POST /agents/{id}/wake`, `POST /agents/wake`
  (public API `wakeAgent`, `wakeAgents`), audited as `agent.wake`; agent capability `wol`.
  Migration `0043`. See [docs/design/wake-on-lan.md](docs/design/wake-on-lan.md).
- **Scheduled and emailed reports.** The service desk, utilisation, profitability and QBR reports
  as PDFs on a cron timetable (weekly, monthly, quarterly presets; last week, month, quarter or 30
  days), mailed one message per recipient to users, client contacts (QBR and their own client's
  service desk report only) and, for admins, other addresses. Each run uses its owner's access at
  the time it's sent, and fails with the reason if that's gone. History with the PDFs (kept 400
  days) and "send now" under Reports → Scheduled. Migration `0045`. See
  [docs/design/scheduled-reports.md](docs/design/scheduled-reports.md).
- **On-call and paging.** Schedules with rotation layers (handovers keep their local time across
  DST), restrictions and overrides; escalation policies with steps, delays and repeats; a
  notification channel kind `oncall` that pages through a policy (always, or only outside a
  business calendar's hours) instead of telling everyone; pages acknowledged from the console,
  a push notification or the short link in a text message, and acknowledging or resolving the
  alert stops them. New channel kinds: text message (Twilio-compatible), PagerDuty (Events API
  v2, resolved with the alert) and Opsgenie. Per-user contact rules and a verified mobile
  number; optional paging for new P1 tickets; an "On call now" chip and a paging timeline on
  alerts; `GET /api/v1/oncall/now`. New permission `oncall.manage`. See
  [docs/design/oncall.md](docs/design/oncall.md).
- **The dashboard as an installable app.** A web app manifest, a service worker for the app
  shell (API responses are never cached), Web Push for alerts, pages and ticket events with an
  Acknowledge action, per-event notification preferences (push and email) and a lock-screen
  privacy switch, and a tab bar at the bottom when installed on a phone. See
  [docs/design/pwa.md](docs/design/pwa.md).
- **Uptime monitors.** Ping, TCP port, HTTP(S) status and keyword, TLS certificate expiry and DNS
  checks, run on a schedule by an agent (the one a monitor names, or the site's designated agent),
  with state, a 90-day availability bar, latency history and certificate details at `/uptime`. An
  `uptime` alert kind on the runner's policy set opens alerts after a number of failed checks in a
  row, for certificates near expiry and for slow answers; they don't count against the runner's
  health. New crate `rmm-checks` holds the checks. See [docs/design/uptime.md](docs/design/uptime.md).
- **Uptime monitors run by the server.** A monitor's runner can be the server instead of an agent,
  for public websites and endpoints. It refuses loopback, private, link-local and cloud metadata
  addresses (after resolving the name, and on every redirect) unless `RMM_UPTIME_ALLOW_PRIVATE=1`;
  URLs with credentials are refused as before. Its alerts come from `uptime` items in All devices
  whose limit covers the monitor's client and site, and have no agent. Migration `0041`.
- **Backup monitoring.** Agents read the last result of Windows Server Backup, Veeam, restic, Borg
  and Time Machine jobs, or the newest file in a backup folder, every hour; `/backups` lists every
  job, devices show a Backups card, and the `backup` alert kind (also an automation trigger) opens
  alerts for failed and stale jobs. See [docs/design/backups.md](docs/design/backups.md).
- QBR blocks "Availability" and "Backup success".
- **Vulnerabilities.** Installed software is matched against a local mirror of the
  distributions' advisories (OSV for Debian, Ubuntu, AlmaLinux, Rocky Linux, Red Hat, SUSE,
  openSUSE and Alpine; the Arch security tracker) and, for Windows applications in a curated
  product map (about 150 built in, admin-editable), NVD; ranked by CISA KEV and EPSS. Feeds sync
  daily for the systems in the fleet (no inventory leaves the server); `rmm-server vuln-import
  <dir>` loads them offline. `/vulnerabilities` by CVE, device and software, what isn't assessed,
  feed status; a CVE page with the fix per device (approve the pending update, or upgrade with the
  catalog package) and accept-risk with expiry; a Vulnerabilities tab on devices; a dashboard
  line; the `vulnerability` alert kind (one alert per device); a QBR block. The agent now reports
  source packages, rpm epochs, Alpine packages and `/etc/os-release` ids, and no longer lists
  removed dpkg packages; older agents read as "not assessed". New environment variables
  `RMM_VULN_*_URL`, `RMM_NVD_API_KEY`, `RMM_VULN_SYNC_HOURS`. Migration `0048`. See
  [docs/design/vulnerabilities.md](docs/design/vulnerabilities.md).

- **Ticketing revamp** (migrations `0053` to `0059`): the service desk now covers what
  ConnectWise Manage and HaloPSA technicians expect. See
  [docs/design/ticketing-revamp.md](docs/design/ticketing-revamp.md) and the decisions in
  [docs/design/psa.md](docs/design/psa.md#ticketing-revamp-2026-11).
  - Categories (three levels, per board) beside the ticket types; type defaults; per-status
    portal label, colour, SLA pause, default status and resolution or time requirements; board
    auto-close, waiting-on-client reminders and a reply mailbox. New permission `desk.manage`
    (admins by default) for the service desk settings.
  - Resources and followers besides the owner, parent and child tickets, ticket links, CC,
    resolution, due date, snooze (follow-up), estimate, contract and billing on the ticket.
  - Markdown replies, notes and resolutions with images, mentions and `#` references; HTML email
    from editable templates (Company settings → Email) with the branded layout; mail on entering
    a status; signatures; blocked senders; email a third party.
  - The tickets list: views and saved views, a filter builder, grouping, kanban, a preview pane,
    inline edits, bulk changes and CSV export.
  - Rules, assignment pools, status transitions, approvals and recurring tickets (Company
    settings → Service desk → Rules, Assignment, Transitions; Tickets → Recurring).
  - The ticket page in three columns with tabs, ticket custom fields, client alert notes,
    presence, an internal summary, pinned entries and a new-ticket drawer with Log a call.
  - The request catalog and the portal ticket page (progress, CC, fields, approvals, reopen,
    rating); suggested articles; the service desk dashboard and wallboard (Tickets → Dashboard);
    the ticket analysis report.
  - **Restricted boards** (`0059`): a board can be limited to teams and named people (Company
    settings → Service desk → edit a board → Access). Nobody else sees its tickets anywhere:
    lists, counts, search, reports, notifications, email, Web Push, webhooks or the API. The
    client portal is unchanged.
  - API v1 and the OpenAPI document cover the revamp's entities; new webhook events
    `ticket.assigned`, `ticket.linked`, `ticket.approval_requested` and `ticket.approval_decided`.

### Changed

- **"Mine" includes tickets where you are a resource**, not only the owner. Snoozed tickets
  (a follow-up time in the future) are left out of the open views and counts until it passes.
- **The SLA pause is a setting of each status** (seeded from the old rule: waiting on the client,
  resolved and closed pause the clock), so nothing changes until a status is edited.
- **Ticket mail is HTML** (with a text part) built from the templates. API and webhook ticket
  payloads gain the new fields; existing fields and parameters are unchanged.
- **Alerts can be without an agent** (migration `0041`): every alert carries its client
  (`alerts.client_id`, filled in for existing rows from the agent's site), and `agent_id` is null
  for alerts of monitors the server runs. In the API, `agent_id`, `hostname` and `site_name` of an
  alert may be null (`site_name` is the monitor's site for monitor alerts). Webhook payloads of
  such alerts have `"agent": null` and a `monitor` object, and their `url` is the alert's page;
  notification payloads add `client` and `monitor`, and leave `agent.id` and `agent.hostname` null.
  The alerts list shows a monitor alert by its monitor ("checked by" the agent or the server).

## [0.2.0] - 2026-11-23

The first release since agent self-update shipped. Everything below is new since `v0.1.1`.
Migrations `0014` to `0035` are new (there is no `0025`) (the upgrade job migrates a `v0.1.1` database through them).

### Added

- **Single sign-on and passkeys.** OIDC sign-in for technicians (Entra ID and Google presets,
  any provider with discovery) with PKCE, IdP groups mapped to role, permissions and clients,
  optional JIT accounts and a require-SSO switch with break-glass admins; WebAuthn passkeys as a
  second factor beside TOTP. See [docs/design/sso.md](docs/design/sso.md).
- **API keys, public REST API and webhooks.** Scoped keys (`rmm_k_…`) for users and service
  accounts, never more than their owner; `/api/v1` with an OpenAPI 3.1 document at
  `/api/openapi.json` and a reference at `/developers`; HMAC-signed ticket and alert webhooks
  through the outbox, with a delivery log. See [docs/design/api.md](docs/design/api.md).
- **Tags, custom fields, agent notes and saved views.** Scripts set custom fields by printing
  `RMM-FIELD name=value`. See [docs/design/fields.md](docs/design/fields.md).
- **Automations.** Policy-set scripts triggered by enrollment, coming back online, a new alert,
  a pending reboot after patching, a tag being added or a custom field changing, and scripts
  that run once per device; with cooldowns, hourly limits and maintenance windows. See
  [docs/design/automations.md](docs/design/automations.md).
- **Software deployment.** A catalog of winget, Chocolatey, apt/dnf packages and uploaded
  MSI/EXE installers, deployed ad hoc or as desired state in policy sets, with third-party update
  reporting. See [docs/design/software.md](docs/design/software.md).
- **Network discovery and SNMP monitoring.** A designated agent per site sweeps its subnets and
  lists unmanaged devices; switches, firewalls and printers are polled over SNMP v2c/v3 with
  device-down, interface-down and threshold alerts. New `rmm-snmp` crate. See
  [docs/design/network.md](docs/design/network.md).
- **Audit export and SIEM stream.** CSV and JSON Lines export (new `audit.read` permission);
  audit events, detections and alerts streamed to syslog (UDP, TCP, TLS) or HTTPS JSON / Splunk
  HEC from a durable outbox. See [docs/design/audit-siem.md](docs/design/audit-siem.md).
- **`rmm-server rotate-data-key`** re-seals everything sealed with `RMM_DATA_KEY` in one
  transaction, with a dry run.
- **Complete backups.** `deploy/backup.sh` saves local object storage beside the database dump,
  `deploy/restore.sh` restores both, and the `restore-drill` CI job proves it. S3 storage is
  tested against MinIO (`s3` CI job).
- **Windows e2e sections** for ConPTY shells, Event Log watchers, patch scans, Defender, the
  sensor and self-update with rollback, and a manual real-host test plan
  ([docs/design/windows-testing.md](docs/design/windows-testing.md)).
- **PSA, the rest of it.** A client portal (`/portal`, emailed sign-in links or password plus
  TOTP) with tickets, public knowledge base and device status; SLA policies per priority with
  business calendars, pausing, warnings and breaches; time entries, timers and timesheets;
  device, user, block-hour, time-and-materials and recurring contracts; invoice runs with gapless
  numbers, PDFs, credit notes and email; QuickBooks Online and Xero sync; scheduling, projects
  with phases and burn-down; reports and a quarterly-review PDF per client.
- **Documentation and password vault.** Per-client Markdown pages with categories, templates,
  revisions, an in-page editor and `.md` import/export; a per-client vault with envelope
  encryption under `RMM_DATA_KEY`, audited and rate-limited reveals, password history and TOTP
  codes; pages linked to tickets. Existing free-text categories are migrated to category rows.
  See [docs/design/documentation.md](docs/design/documentation.md).
- **Policy management.** One model replaces four: device categories, one tree of policy sets
  with per-field overrides, assignments per client and site, and single-device pins. Alert
  policies, scheduled scripts, patching, security, remote access and agent updates all live in
  sets. `0022_policies.sql` migrates the old per-feature tables. See
  [docs/design/policies.md](docs/design/policies.md).
- **Our own antivirus engine.** Hash and YARA scanning from signed signature databases
  (`rmm-sign build-db`), Linux on-access blocking with fanotify, fleet reputation (alert only,
  never an automatic block) and a console. See [docs/design/antivirus.md](docs/design/antivirus.md).
- **Endpoint protection.** The sensor, its behaviour rule engine, response actions (kill tree,
  quarantine, isolate host, triage package), the investigation UI and prevention with canary
  rollout, rollback and a kill switch.
- **Agent auto-update from `main`.** Builds from `main` are numbered as pre-releases of the next
  patch and offered to connected agents; the server sweeps online agents for new releases.
- **Day-to-day tooling.** Maintenance windows and snoozes, patch health, process list with kill,
  file browser and transfer, bulk actions on everything a filter matches.
- **Production readiness.** Attachments up to `RMM_ATTACHMENT_MAX_MB`, streamed to local or S3
  storage, with links for large email attachments; Prometheus `/metrics` and JSON request logs;
  the load generator (`rmm-loadgen`) and a load test at 10,000 agents
  ([docs/research/load-test-2026-11.md](docs/research/load-test-2026-11.md)).
- **MSI packages** written by the server (no WiX), and Windows agent hardening: job persistence,
  Job Objects, sealed 2FA secrets (`RMM_DATA_KEY`).
- **CI.** The `upgrade` job (migrates the previous release's data and reruns the e2e suite on
  it), the Windows e2e on `windows-latest` (MSI install, upgrade and uninstall, service, jobs),
  and Playwright visual and accessibility tests.
- Operator guide ([docs/OPERATOR.md](docs/OPERATOR.md)), this changelog and the release
  checklist ([docs/RELEASING.md](docs/RELEASING.md)).

### Changed

- **Agent search and dashboard health read stored columns** (`pg_trgm` indexes and per-agent
  health kept current by triggers). At 10,000 agents search went from ~840 ms to ~16 ms and the
  dashboard from ~260 ms to ~50 ms. The migration needs the `pg_trgm` extension.
- **IMAP, SMTP and webhook-channel secrets are sealed** with `RMM_DATA_KEY`; they were stored in
  plaintext. A server holding sealed values refuses to start without the key. Change those
  passwords if old backups matter to you.
- **Web console redesign:** navy rail, Geist, refreshed design tokens, light and dark themes, a
  component library on Bits UI, grouped sidebar, client switcher and command palette.
- The agent shows the detail of a failed update on its page.
- Privileged file handling in the agent is hardened against links and path tricks.
- The project is licensed AGPL-3.0-or-later (licence text added).
- Workspace crates are versioned 0.2.0. Release agents take their version from the git tag
  (`RMM_AGENT_VERSION`), so this only changes what unreleased local builds report.

### Fixed

- Windows: typing `exit` in a web terminal now ends the session (ConPTY exit watcher); the update
  watchdog treats "service already running" as success instead of rolling back; the quarantine
  guard honours `%SystemRoot%`; uninstall removes `rmm-agent.old.exe` and `.new.exe`.
- The `upgrade` CI job no longer fails when the previous release predates documentation pages:
  the seed probes for the route and the e2e reads pages back only if any were created.
- Windows: agents stop promptly with a job running; MSIs are written as version 3 compound files
  with a Windows-1252 code page.
- Several e2e and CI deflakes (rollup check, sensor-crash lookup, reputation test programs).

## [0.1.1] - 2026-11-11

First signed agent release: agents update themselves to newer builds signed with the release key
(`rmm-sign`), with a watchdog that rolls back a build that cannot reconnect. Server image build
fixes (detection content copied into the build stages) and Windows path-exclusion fixes.

[Unreleased]: https://github.com/ItzLcky/rivvie-rmm/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/ItzLcky/rivvie-rmm/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/ItzLcky/rivvie-rmm/releases/tag/v0.1.1
