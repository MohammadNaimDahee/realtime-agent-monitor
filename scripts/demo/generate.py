#!/usr/bin/env python3
"""Generate a synthetic, fully fictional set of agent logs for demos and README screenshots.

Nothing here comes from real transcripts. Usage:

    python3 scripts/demo/generate.py /tmp/fp-demo
    CLAUDE_CONFIG_DIR=/tmp/fp-demo/claude CODEX_HOME=/tmp/fp-demo/codex \
        cargo run -p fleetperch -- start --data-dir /tmp/fp-demo/data --port 7498
"""

import json
import random
import sys
import uuid
from datetime import datetime, timedelta, timezone
from pathlib import Path

random.seed(7)
NOW = datetime.now(timezone.utc)
HOME = "/Users/demo"


def iso(t: datetime) -> str:
    return t.strftime("%Y-%m-%dT%H:%M:%S.") + f"{t.microsecond // 1000:03d}Z"


def uid() -> str:
    return str(uuid.UUID(int=random.getrandbits(128), version=4))


# ---------------------------------------------------------------- Claude Code

class ClaudeSession:
    def __init__(self, root: Path, project: str, branch: str, model: str, start: datetime, title: str):
        self.id = uid()
        self.cwd = f"{HOME}/code/{project}"
        self.branch, self.model, self.t = branch, model, start
        self.root = root
        self.lines: list[dict] = []
        self.parent = None
        self.title = title
        self.sub_files: dict[str, list[dict]] = {}

    def _base(self, kind: str, sidechain=False, agent_id=None) -> dict:
        u = uid()
        rec = {
            "parentUuid": self.parent, "isSidechain": sidechain, "userType": "external",
            "cwd": self.cwd, "sessionId": self.id, "version": "2.1.341", "gitBranch": self.branch,
            "type": kind, "uuid": u, "timestamp": iso(self.t),
        }
        if agent_id:
            rec["agentId"] = agent_id
        self.parent = u
        return rec

    def tick(self, lo=2, hi=20):
        self.t += timedelta(seconds=random.uniform(lo, hi))

    def prompt(self, text: str):
        r = self._base("user")
        r["message"] = {"role": "user", "content": text}
        self.lines.append(r)
        self.tick(2, 6)

    def _assistant(self, blocks: list, out=None, model=None, agent_id=None):
        r = self._base("assistant", sidechain=bool(agent_id), agent_id=agent_id)
        r["message"] = {
            "id": "msg_" + uid().replace("-", "")[:20], "type": "message", "role": "assistant",
            "model": model or self.model, "content": blocks,
            "usage": {
                "input_tokens": random.randint(2, 40),
                "cache_creation_input_tokens": random.randint(200, 4000),
                "cache_read_input_tokens": random.randint(20_000, 160_000),
                "output_tokens": out or random.randint(80, 1400),
            },
        }
        (self.sub_files[agent_id] if agent_id else self.lines).append(r)
        self.tick()

    def say(self, text: str, **kw):
        self._assistant([{"type": "text", "text": text}], **kw)

    def think(self):
        self._assistant([{"type": "thinking", "thinking": "", "signature": "sig"}])

    def tool(self, name: str, inp: dict, result: str, is_error=False, agent_id=None, model=None):
        tid = "toolu_" + uid().replace("-", "")[:22]
        self._assistant([{"type": "tool_use", "id": tid, "name": name, "input": inp}], agent_id=agent_id, model=model)
        r = self._base("user", sidechain=bool(agent_id), agent_id=agent_id)
        r["message"] = {"role": "user", "content": [{"tool_use_id": tid, "type": "tool_result", "content": result, "is_error": is_error}]}
        (self.sub_files[agent_id] if agent_id else self.lines).append(r)
        self.tick(1, 30)

    def bash(self, cmd: str, out: str = "", fail=False, desc=""):
        self.tool("Bash", {"command": cmd, "description": desc or cmd.split()[0]}, out or ("ok" if not fail else "error"), is_error=fail)

    def edit(self, path: str, old: str, new: str):
        self.tool("Edit", {"file_path": f"{self.cwd}/{path}", "old_string": old, "new_string": new}, "The file has been updated.")

    def write(self, path: str, content: str):
        self.tool("Write", {"file_path": f"{self.cwd}/{path}", "content": content}, "File created successfully.")

    def read(self, path: str):
        self.tool("Read", {"file_path": f"{self.cwd}/{path}"}, "(file contents)")

    def subagent(self, kind: str, description: str, steps: list):
        agent_id = uid().replace("-", "")[:17]
        tid = "toolu_" + uid().replace("-", "")[:22]
        self._assistant([{"type": "tool_use", "id": tid, "name": "Agent", "input": {"subagent_type": kind, "description": description, "prompt": description}}])
        self.sub_files[agent_id] = []
        saved = self.parent
        self.parent = None
        r = self._base("user", sidechain=True, agent_id=agent_id)
        r["message"] = {"role": "user", "content": description}
        self.sub_files[agent_id].append(r)
        for name, inp, res in steps:
            self.tool(name, inp, res, agent_id=agent_id, model="claude-haiku-5-5")
        self._assistant([{"type": "text", "text": f"{kind} finished: {description.lower()}."}], agent_id=agent_id, model="claude-haiku-5-5")
        self.parent = saved
        r = self._base("user")
        r["message"] = {"role": "user", "content": [{"tool_use_id": tid, "type": "tool_result", "content": "Subagent report ready."}]}
        self.lines.append(r)
        self.sub_meta = getattr(self, "sub_meta", {})
        self.sub_meta[agent_id] = {"agentType": kind, "isBuiltIn": kind == "Explore", "description": description, "toolUseId": tid, "spawnDepth": 1, "model": "claude-haiku-5-5", "finished": True}

    def end_turn(self):
        r = self._base("system")
        r.update({"subtype": "turn_duration", "durationMs": random.randint(20_000, 400_000), "isMeta": False})
        self.lines.append(r)
        self.tick(60, 600)

    def save(self):
        slug = self.cwd.replace("/", "-")
        d = self.root / "projects" / slug
        d.mkdir(parents=True, exist_ok=True)
        lines = self.lines + [{"type": "ai-title", "aiTitle": self.title, "sessionId": self.id}]
        (d / f"{self.id}.jsonl").write_text("".join(json.dumps(x) + "\n" for x in lines))
        for agent_id, recs in self.sub_files.items():
            sd = d / self.id / "subagents"
            sd.mkdir(parents=True, exist_ok=True)
            (sd / f"agent-{agent_id}.jsonl").write_text("".join(json.dumps(x) + "\n" for x in recs))
            (sd / f"agent-{agent_id}.meta.json").write_text(json.dumps(self.sub_meta[agent_id]))


FILES = {
    "acme-storefront": ["src/search/SearchPage.tsx", "src/cart/useCart.ts", "src/api/products.ts", "src/components/Filters.tsx"],
    "payments-api": ["src/webhooks/stripe.ts", "src/disputes/evidence.ts", "src/routes/disputes.ts", "test/disputes.test.ts"],
    "trailmate-mobile": ["src/screens/MapScreen.tsx", "src/theme/colors.ts", "src/tiles/cache.ts", "src/hooks/useTiles.ts"],
    "acme-docs": ["src/content/docs/api/refunds.md", "src/content/docs/api/payouts.md", "scripts/check-links.mjs"],
    "platform-infra": ["modules/rds/main.tf", "envs/staging/secrets.tf", "scripts/rotate.sh"],
}
TEST_CMD = {
    "acme-storefront": "pnpm test",
    "payments-api": "npm test",
    "trailmate-mobile": "npx jest",
    "acme-docs": "pnpm check-links",
    "platform-infra": "terraform validate",
}


def claude_sessions(root: Path):
    sessions = []

    # 1. Live, currently working: checkout flow
    s = ClaudeSession(root, "acme-storefront", "feat/checkout-v2", "claude-opus-5-5", NOW - timedelta(minutes=48), "Checkout v2 with saved addresses")
    s.prompt("Add saved shipping addresses to the checkout flow. Reuse the address form and keep the tests green.")
    s.think()
    s.subagent("Explore", "Find the checkout and address components", [
        ("Grep", {"pattern": "AddressForm", "path": s.cwd}, "src/checkout/AddressForm.tsx\nsrc/account/Addresses.tsx"),
        ("Read", {"file_path": f"{s.cwd}/src/checkout/Checkout.tsx"}, "(file contents)"),
        ("Read", {"file_path": f"{s.cwd}/src/api/addresses.ts"}, "(file contents)"),
    ])
    s.say("The address form already lives in `src/checkout/AddressForm.tsx`. I'll add a saved-address picker above it and load addresses from the account API.")
    s.write("src/checkout/SavedAddresses.tsx", "export function SavedAddresses({ addresses, onPick }: Props) {\n  return (\n    <ul role=\"listbox\">\n      {addresses.map((a) => (\n        <li key={a.id} onClick={() => onPick(a)}>{a.line1}, {a.city}</li>\n      ))}\n    </ul>\n  );\n}\n")
    s.edit("src/checkout/Checkout.tsx", "<AddressForm value={address} onChange={setAddress} />", "<SavedAddresses addresses={saved} onPick={setAddress} />\n      <AddressForm value={address} onChange={setAddress} />")
    s.edit("src/api/addresses.ts", "export async function listAddresses() {}", "export async function listAddresses(): Promise<Address[]> {\n  const res = await http.get(\"/v1/me/addresses\");\n  return res.data.items;\n}")
    s.bash("pnpm test checkout", "FAIL src/checkout/Checkout.test.tsx\n  ✕ renders saved addresses (42 ms)", fail=True, desc="Run checkout tests")
    s.edit("src/checkout/Checkout.test.tsx", "render(<Checkout />)", "server.use(addressesHandler([home, office]));\n    render(<Checkout />)")
    s.bash("pnpm test checkout", "PASS src/checkout/Checkout.test.tsx (14 tests)", desc="Run checkout tests")
    s.bash("pnpm typecheck", "No errors", desc="Typecheck")
    s.say("Saved addresses now show above the form and all 14 checkout tests pass.")
    s.end_turn()
    s.t = NOW - timedelta(minutes=6)
    s.prompt("Also let people set a default address from the picker, and run the whole suite.")
    s.think()
    s.read(".env.local")
    s.edit("src/checkout/SavedAddresses.tsx", "<li key={a.id} onClick={() => onPick(a)}>", "<li key={a.id} aria-selected={a.isDefault} onClick={() => onPick(a)}>")
    s.edit("src/api/addresses.ts", "return res.data.items;", "return res.data.items;\n}\n\nexport const setDefaultAddress = (id: string) => http.post(`/v1/me/addresses/${id}/default`);")
    s.bash("pnpm test", "Tests: 212 passed, 212 total", desc="Run all tests")
    s.t = NOW - timedelta(seconds=25)
    s.tool("Bash", {"command": "pnpm build", "description": "Production build"}, "built in 8.4s")
    sessions.append(s)

    # 2. Payments API refactor with a force-push and an .env read (attention)
    s = ClaudeSession(root, "payments-api", "fix/idempotency", "claude-opus-5-5", NOW - timedelta(minutes=24), "Idempotent refund endpoint")
    s.prompt("Refunds are sometimes applied twice when the client retries. Make POST /refunds idempotent.")
    s.think()
    s.read("src/routes/refunds.ts")
    s.read(".env")
    s.say("I'll key refunds on the `Idempotency-Key` header and store the first response for 24 hours.")
    s.write("migrations/0042_idempotency_keys.sql", "CREATE TABLE idempotency_keys (\n  key TEXT PRIMARY KEY,\n  response JSONB NOT NULL,\n  created_at TIMESTAMPTZ NOT NULL DEFAULT now()\n);\n")
    s.edit("src/routes/refunds.ts", "router.post('/refunds', async (req, res) => {", "router.post('/refunds', idempotent({ ttl: '24h' }), async (req, res) => {")
    s.write("src/middleware/idempotent.ts", "export function idempotent(opts: { ttl: string }) {\n  return async (req, res, next) => {\n    const key = req.header('Idempotency-Key');\n    if (!key) return next();\n    const hit = await store.get(key);\n    if (hit) return res.status(hit.status).json(hit.body);\n    res.on('finish', () => store.put(key, res.locals.body, opts.ttl));\n    next();\n  };\n}\n")
    s.bash("npm run migrate", "Applied 0042_idempotency_keys", desc="Run migrations")
    s.bash("npm test -- refunds", "Tests: 31 passed", desc="Run refund tests")
    s.subagent("code-reviewer", "Review the idempotency change", [
        ("Read", {"file_path": f"{s.cwd}/src/middleware/idempotent.ts"}, "(file contents)"),
        ("Grep", {"pattern": "Idempotency-Key", "path": s.cwd}, "src/middleware/idempotent.ts"),
    ])
    s.bash("git push --force origin fix/idempotency", "+ 3f2a1c9...8be04d1 fix/idempotency -> fix/idempotency (forced update)", desc="Push branch")
    s.say("Refunds are idempotent per `Idempotency-Key`; replays return the stored response. Reviewed, migrated and pushed.")
    s.end_turn()
    sessions.append(s)

    # 3. Mobile app crash fix (finished)
    s = ClaudeSession(root, "trailmate-mobile", "main", "claude-fable-5-2", NOW - timedelta(hours=20), "Fix crash when GPS permission is denied")
    s.prompt("The app crashes on Android when the user denies location permission. Fix it and add a test.")
    s.think()
    s.read("src/screens/MapScreen.tsx")
    s.edit("src/screens/MapScreen.tsx", "const loc = await Location.getCurrentPositionAsync();", "const { status } = await Location.requestForegroundPermissionsAsync();\n  if (status !== 'granted') return setMode('manual');\n  const loc = await Location.getCurrentPositionAsync();")
    s.write("src/screens/__tests__/MapScreen.test.tsx", "it('falls back to manual mode when permission is denied', async () => {\n  mockPermission('denied');\n  render(<MapScreen />);\n  expect(await screen.findByText('Enter a location')).toBeVisible();\n});\n")
    s.bash("npx jest MapScreen", "PASS (3 tests)", desc="Run tests")
    s.say("Denying permission now switches the map to manual entry instead of crashing.")
    s.end_turn()
    sessions.append(s)

    # 4. Docs site (Explore + many edits)
    s = ClaudeSession(root, "acme-docs", "main", "claude-haiku-5-5", NOW - timedelta(days=1, hours=4), "Document the webhooks API")
    s.prompt("Write a docs page for webhooks: events, signing, retries. Link it from the sidebar.")
    s.subagent("Explore", "Collect webhook event types from the API", [
        ("Grep", {"pattern": "emitWebhook\\(", "path": s.cwd}, "12 matches"),
    ])
    s.write("src/content/docs/webhooks.md", "---\ntitle: Webhooks\n---\n\nAcme sends a POST request for each event.\n\n## Verifying signatures\n\nEach request carries an `Acme-Signature` header.\n")
    s.edit("astro.config.mjs", "{ label: 'API', items: [", "{ label: 'API', items: [\n        'webhooks',")
    s.bash("pnpm build", "12 page(s) built", desc="Build docs")
    s.say("Added /webhooks with event types, signature verification and retry schedule.")
    s.end_turn()
    sessions.append(s)

    # 5. Infra cleanup with a risky rm -rf and a loop of retries
    s = ClaudeSession(root, "platform-infra", "chore/terraform-1.12", "claude-opus-5-5", NOW - timedelta(minutes=16), "Upgrade Terraform providers")
    s.prompt("Upgrade the AWS provider to 6.x and fix the plan.")
    s.bash("rm -rf .terraform", "", desc="Clear provider cache")
    for _ in range(4):
        s.bash("terraform init -upgrade", "Error: Failed to query available provider packages", fail=True, desc="Init")
    s.edit("versions.tf", 'version = "~> 5.80"', 'version = "~> 6.4"')
    s.bash("terraform init -upgrade", "Terraform has been successfully initialized!", desc="Init")
    s.bash("terraform plan", "Plan: 0 to add, 3 to change, 0 to destroy.", desc="Plan")
    s.say("Provider upgraded to 6.4; the plan changes 3 resources in place (tag format).")
    s.end_turn()
    sessions.append(s)

    # Older history for charts
    extra = [
        ("acme-storefront", "feat/search", "claude-opus-5-5", 3, "Product search with filters"),
        ("payments-api", "main", "claude-fable-5-2", 4, "Add Stripe webhook retries"),
        ("trailmate-mobile", "feat/offline", "claude-opus-5-5", 5, "Offline map tiles"),
        ("acme-storefront", "main", "claude-haiku-5-5", 6, "Fix flaky cart test"),
        ("acme-docs", "main", "claude-haiku-5-5", 0.25, "Fix broken links in the API reference"),
        ("payments-api", "feat/disputes", "claude-opus-5-5", 0.45, "Dispute evidence upload"),
        ("trailmate-mobile", "main", "claude-fable-5-2", 0.6, "Dark mode for the map screen"),
        ("platform-infra", "main", "claude-opus-5-5", 0.8, "Rotate the staging database credentials"),
    ]
    for project, branch, model, days, title in extra:
        s = ClaudeSession(root, project, branch, model, NOW - timedelta(days=days, hours=random.randint(1, 8) if days >= 1 else 0), title)
        s.prompt(f"{title}.")
        files = FILES[project]
        for _ in range(random.randint(4, 9)):
            s.think()
            s.read(random.choice(files))
            s.edit(random.choice(files), "const result = await load();", "const result = await load({ retry: 2 });\nif (!result.ok) throw new LoadError(result);")
            cmd = TEST_CMD[project]
            s.bash(cmd, "1 failing" if random.random() < 0.2 else "all tests passed", fail=random.random() < 0.2, desc="Run tests")
        s.say(f"Done: {title.lower()}.")
        s.end_turn()
        sessions.append(s)

    agents = root / "agents"
    agents.mkdir(parents=True, exist_ok=True)
    for name in ("code-reviewer", "test-writer", "security-auditor"):
        (agents / f"{name}.md").write_text(f"---\nname: {name}\ndescription: demo\n---\n")
    for s in sessions:
        s.save()


# ---------------------------------------------------------------- Codex CLI

def codex_session(root: Path, project: str, branch: str, start: datetime, prompt: str, steps: list, answer: str):
    sid = uid()
    t = start
    cwd = f"{HOME}/code/{project}"
    recs = []
    n = 0

    def add(kind, payload, dt=3.0):
        nonlocal t, n
        recs.append({"timestamp": iso(t), "type": kind, "payload": payload, "ordinal": n})
        n += 1
        t += timedelta(seconds=random.uniform(1, dt))

    def item(it, dt=8.0):
        add("event_msg", {"type": "item_completed", "thread_id": sid, "turn_id": "t1", "item": it}, dt)

    add("session_meta", {"id": sid, "timestamp": iso(t), "cwd": cwd, "originator": "codex_cli_rs", "cli_version": "0.211.0", "source": "cli", "git": {"branch": branch, "commit_hash": "abc"}})
    add("turn_context", {"turn_id": "t1", "cwd": cwd, "approval_policy": "on-request", "model": "gpt-6.1-codex", "effort": "medium"})
    item({"type": "UserMessage", "id": uid(), "content": [{"type": "text", "text": prompt, "text_elements": []}]})
    for st in steps:
        if st[0] == "cmd":
            _, cmd, code, out = st
            item({"type": "CommandExecution", "id": uid(), "command": ["/bin/zsh", "-lc", cmd], "cwd": cwd, "status": "completed", "exit_code": code, "aggregated_output": out, "duration": {"secs": random.randint(1, 40), "nanos": 0}}, 30)
        else:
            _, path, diff = st
            item({"type": "FileChange", "id": uid(), "status": "completed", "changes": {f"{cwd}/{path}": {"type": "update", "unified_diff": diff, "move_path": None}}})
        add("event_msg", {"type": "token_count", "info": {"last_token_usage": {"input_tokens": random.randint(8000, 40000), "cached_input_tokens": random.randint(4000, 30000), "output_tokens": random.randint(200, 1500), "reasoning_output_tokens": random.randint(100, 600), "total_tokens": 20000}, "model_context_window": 400000}, "rate_limits": None})
    item({"type": "AgentMessage", "id": uid(), "content": [{"type": "text", "text": answer}], "phase": "final"})
    add("event_msg", {"type": "task_complete", "turn_id": "t1", "last_agent_message": answer})

    d = root / "sessions" / start.strftime("%Y/%m/%d")
    d.mkdir(parents=True, exist_ok=True)
    (d / f"rollout-{start.strftime('%Y-%m-%dT%H-%M-%S')}-{sid}.jsonl").write_text("".join(json.dumps(r) + "\n" for r in recs))


def codex_sessions(root: Path):
    codex_session(root, "payments-api", "feat/payouts", NOW - timedelta(minutes=95),
                  "Add a weekly payout report endpoint with CSV export",
                  [("cmd", "rg -n payout src", 0, "src/payouts/service.ts"),
                   ("file", "src/payouts/report.ts", "@@ -0,0 +1,6 @@\n+export async function weeklyReport(range: Range) {\n+  const rows = await db.payouts.between(range);\n+  return toCsv(rows);\n+}\n"),
                   ("file", "src/routes/payouts.ts", "@@ -12 +12,3 @@\n-router.get('/payouts', list);\n+router.get('/payouts', list);\n+router.get('/payouts/report.csv', report);\n"),
                   ("cmd", "npm test -- payouts", 1, "1 failing: report includes pending payouts"),
                   ("file", "src/payouts/report.ts", "@@ -2 +2 @@\n-  const rows = await db.payouts.between(range);\n+  const rows = await db.payouts.between(range, { status: 'paid' });\n"),
                   ("cmd", "npm test -- payouts", 0, "8 passing")],
                  "Added GET /payouts/report.csv (paid payouts only); payout tests pass.")
    codex_session(root, "acme-storefront", "chore/deps", NOW - timedelta(hours=26),
                  "Update React and Vite to the latest versions and fix any breakage",
                  [("cmd", "pnpm up react react-dom vite -L", 0, "Packages: +4 -4"),
                   ("cmd", "pnpm build", 1, "error TS2322: Type 'string' is not assignable"),
                   ("file", "src/components/Price.tsx", "@@ -4 +4 @@\n-  amount: string;\n+  amount: number;\n"),
                   ("cmd", "pnpm build", 0, "built in 7.9s")],
                  "Upgraded React and Vite; fixed one type error in Price.")
    codex_session(root, "platform-infra", "main", NOW - timedelta(days=3, hours=5),
                  "Add a CloudWatch alarm for 5xx rate on the API load balancer",
                  [("file", "modules/alb/alarms.tf", "@@ -0,0 +1,5 @@\n+resource \"aws_cloudwatch_metric_alarm\" \"alb_5xx\" {\n+  threshold = 5\n+}\n"),
                   ("cmd", "terraform validate", 0, "Success!")],
                  "Added the alb_5xx alarm (threshold 5% over 5 minutes).")
    codex_session(root, "trailmate-mobile", "main", NOW - timedelta(days=4, hours=2),
                  "Speed up the cold start on Android",
                  [("cmd", "npx react-native-bundle-visualizer", 0, "bundle 3.1 MB"),
                   ("file", "src/App.tsx", "@@ -1,2 +1,2 @@\n-import { Charts } from './charts';\n+const Charts = lazy(() => import('./charts'));\n"),
                   ("cmd", "npm test", 0, "42 passing")],
                  "Lazy-loaded the charts module; cold start dropped from 2.4s to 1.6s on a Pixel 7.")


def main():
    if len(sys.argv) != 2:
        sys.exit("usage: generate.py <output-dir>")
    out = Path(sys.argv[1])
    claude_sessions(out / "claude")
    codex_sessions(out / "codex")
    print(f"demo logs written to {out}/claude and {out}/codex")


if __name__ == "__main__":
    main()
