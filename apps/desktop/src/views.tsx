import { useState, type ReactNode } from "react";

import {
  Search,
  Check,
  Activity,
  ArrowRight,
  Clock3,
  Globe,
  Download,
  ScanLine,
  Server,
  ChevronDown,
  CircleCheck,
  CircleAlert,
  KeyRound,
  Pause,
  Play,
  RefreshCw,
  Timer,
  Trash2,
  ShieldCheck,
  Cable,
  Route,
  ShieldQuestion,
} from "lucide-react";
import {
  duration,
  translate,
  time,
  states,
  zones,
  type Snapshot,
  type Entry,
  type T,
  type Request,
} from "./model";
import { Campus } from "./campus";
import { Confirm } from "./settings";

type Props = {
  s: Snapshot;
  t: T;
  run: (r: Request) => Promise<boolean>;
  busy: boolean;
};
export function Metric({
  icon,
  label,
  value,
}: {
  icon?: ReactNode;
  label: string;
  value: string | number;
}) {
  return (
    <div className="metric card">
      <p>
        {icon}
        {label}
      </p>
      <strong>{value}</strong>
    </div>
  );
}
type GuidedProps = Props & { settings: () => void };
function Guidance({ s, t, settings }: GuidedProps) {
  const dorm =
    s.zone === "dorm" &&
    s.state === "AuthRequired" &&
    (!s.network_id || s.config.dorm_network !== s.network_id);
  const account = !s.configured || s.state === "CredentialsInvalid";
  const help: Record<string, string> = {
    Paused:
      s.detail === "History recovered; monitoring stopped"
        ? translate(t, s.detail)
        : "",
    AuthRequired:
      s.detail === "Teaching network not trusted"
        ? t(
            "打开网络诊断，核验并记住当前教学区网络。",
            "Verify and remember this teaching network in Diagnostics.",
          )
        : translate(t, s.detail),
    DnsFailure: s.diagnostics?.fake
      ? t(
          "代理返回了虚拟地址。请让代理为 net.szu.edu.cn 返回真实地址，再运行诊断。",
          "Configure real DNS answers for net.szu.edu.cn in your proxy, then run Diagnostics.",
        )
      : t(
          "域名解析失败。检查 DNS、代理和 VPN 设置，然后重新检测。",
          "Check DNS, proxy and VPN settings, then run diagnostics again.",
        ),
    NoNetwork: t(
      "未找到可用网络。检查网线或 Wi-Fi 连接后再检测。",
      "Check your cable or Wi-Fi connection and retry.",
    ),
    OutsideCampus: t(
      "未识别到校园网认证页。请检查连接的网络和区域设置。",
      "Check the network and zone. No supported campus portal was identified.",
    ),
    Degraded:
      s.diagnostics?.session === "online"
        ? t(
            "学校确认已登录，外网检测暂时失败。守护会自动复查，无需重新登录。",
            "Your campus session is active. Internet access will be rechecked automatically.",
          )
        : s.detail === "IPv4 Srun redirect detected but not verified" ||
            s.detail === "Campus session query limited; login paused" ||
            s.detail === "Campus session address or zone mismatch" ||
            s.detail ===
              "Campus session response has conflicting status fields" ||
            s.detail ===
              "Campus session offline but portal verification failed" ||
            s.detail === "Cannot persist authentication guard" ||
            s.detail ===
              "Tunnel is the default route and no unique physical adapter was found"
          ? translate(t, s.detail)
          : t(
              "连接检测结果不一致。请用浏览器检查能否访问外网。",
              "Probe results disagree. Check internet access in your browser.",
            ),
    Backoff: t(
      "冷却期间仍可检测网络，重复点击认证不会加快恢复。",
      "You can check connectivity during cooldown. Repeated sign-in requests will not shorten it.",
    ),
  };
  const text = account
    ? s.state === "CredentialsInvalid"
      ? t(
          "账号或密码被拒绝，已停止重试。",
          "Sign-in rejected. Retries have stopped.",
        )
      : s.username
        ? t(
            "本次会话没有可用密码，请重新输入。",
            "Re-enter your password for this session.",
          )
        : t(
            "尚未设置账号，当前只能检测连接。",
            "Set up an account to enable sign-in.",
          )
    : dorm
      ? t(
          "当前宿舍网络未获得明文认证授权。请先确认网络可信。",
          "This dorm network has no HTTP approval. Confirm that you trust it first.",
        )
      : help[s.state];
  if (!text) return null;
  return (
    <div className="hint row">
      <p>{text}</p>
      {(account || dorm || s.state === "OutsideCampus") && (
        <button type="button" onClick={settings}>
          {t("前往设置", "Open settings")}
          <ArrowRight />
        </button>
      )}
    </div>
  );
}
export function Overview(props: GuidedProps) {
  const { s, t, busy, run } = props;
  const online = s.state === "Online",
    paused = !s.active,
    locked = s.state === "CredentialsInvalid",
    cooldown = s.state === "Backoff" && s.auth_retry_at;
  return (
    <>
      <section className="connection">
        <div
          className="hero"
          data-tone={
            online
              ? "online"
              : paused
                ? "idle"
                : locked || s.state === "NoNetwork"
                  ? "error"
                  : "waiting"
          }
        >
          <Campus />
          <div className="hero-copy">
            <div className="zone">
              <span className={"dot " + s.state} />
              {t(...pair(zones, s.zone))} ·{" "}
              {s.active
                ? t("守护中", "Guard active")
                : t("手动模式", "Manual mode")}
            </div>
            <h2 aria-live="polite">{t(...pair(states, s.state))}</h2>
            {(locked || cooldown) && (
              <p role="status" className="relative mb-2 text-sm">
                {locked
                  ? t(
                      "请在设置中更新账号或密码后再认证。",
                      "Update your account or password in Settings.",
                    )
                  : t("最早可再次认证", "Next sign-in allowed at") +
                    " " +
                    time(s.auth_retry_at ?? null, true)}
              </p>
            )}
            <div className="actions">
              <button disabled={busy} onClick={() => run({ op: "check" })}>
                <RefreshCw />
                {t("立即检测", "Check")}
              </button>
              <button
                disabled={busy || !s.configured || locked || !!cooldown}
                onClick={() => run({ op: "login" })}
              >
                <KeyRound />
                {t("立即认证", "Sign in")}
              </button>
              <button
                disabled={busy}
                onClick={() => run({ op: paused ? "resume" : "pause" })}
              >
                {paused ? <Play /> : <Pause />}
                {paused ? t("恢复", "Resume") : t("暂停", "Pause")}
              </button>
            </div>
          </div>
        </div>
        {s.diagnostics && (
          <div className="link-details">
            <span>
              {s.diagnostics.session === "online" ? (
                <ShieldCheck />
              ) : (
                <ShieldQuestion />
              )}
              {t("校园认证", "Session")}
              {s.diagnostics.session === "online" ? (
                <span className="sr-only">{t("通过", "Active")}</span>
              ) : s.diagnostics.session === "offline" ? (
                t("需登录", "Sign-in needed")
              ) : (
                t("未确认", "Unknown")
              )}
            </span>
            <span>
              <Cable />
              {s.diagnostics.physical
                ? t("物理网卡直连", "Physical adapter")
                : t("系统路由", "System route")}
            </span>
            {s.diagnostics.tunnel && (
              <span>
                <Route />
                {t("虚拟默认路由", "Virtual default route")}
              </span>
            )}
          </div>
        )}
      </section>
      <Guidance {...props} />
      <div className="readings">
        <Metric
          icon={<Clock3 />}
          label={t("本次在线", "Session")}
          value={duration(
            s.online_since ? Date.now() / 1000 - s.online_since : null,
          )}
        />
        <Metric
          icon={<Activity />}
          label={t("检测耗时", "Check time")}
          value={s.latency_ms == null ? "—" : s.latency_ms + " ms"}
        />
        <Metric
          icon={<Timer />}
          label={t("下次检测", "Next check")}
          value={time(s.next_check)}
        />
      </div>
    </>
  );
}
export function pair(
  dict: Record<string, string[]>,
  name: string,
): [string, string] {
  return [dict[name]?.[0] ?? name, dict[name]?.[1] ?? name];
}
export function History({
  t,
  entries,
  more,
  run,
  busy,
}: Omit<Props, "s"> & { entries: Entry[] | null; more?: () => void }) {
  const [clear, setClear] = useState(false),
    [filter, setFilter] = useState(""),
    [query, search] = useState("");
  const data = entries?.filter(
    (e) =>
      (!filter || e.state === filter) &&
      (!query.trim() ||
        [t(...pair(states, e.state)), translate(t, e.detail), time(e.ts, true)]
          .join(" ")
          .toLowerCase()
          .includes(query.trim().toLowerCase())),
  );
  const date = (ts: number) =>
    new Date(ts * 1000).toLocaleDateString(t("zh-CN", "en-US"), {
      month: "short",
      day: "numeric",
      weekday: "short",
    });
  return (
    <section className={more ? "card activity" : "card activity journal"}>
      <div className="row">
        <h2>
          {more
            ? t("最近活动", "Recent activity")
            : t("事件记录", "Event history")}
        </h2>
        {more ? (
          <button className="ghost" onClick={more}>
            {t("查看全部", "View all")} <ArrowRight />
          </button>
        ) : (
          <div className="log-tools">
            <label>
              <Search />
              <input
                type="search"
                aria-label={t("搜索记录", "Search events")}
                placeholder={t("搜索记录", "Search events")}
                value={query}
                onChange={(e) => search(e.target.value)}
              />
            </label>
            <select
              aria-label={t("筛选状态", "Filter by state")}
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
            >
              <option value="">{t("全部状态", "All states")}</option>
              {Object.keys(states).map((k) => (
                <option key={k} value={k}>
                  {t(...pair(states, k))}
                </option>
              ))}
            </select>
            <button
              title={t("清空全部记录", "Clear all events")}
              disabled={busy}
              onClick={() => setClear(true)}
            >
              <Trash2 />
              <span className="sr-only">{t("清空", "Clear")}</span>
            </button>
          </div>
        )}
      </div>
      {!data?.length && (
        <p className="py-5 text-center">
          {data
            ? t("还没有匹配的活动", "No matching activity")
            : t("读取中…", "Loading…")}
        </p>
      )}
      {!more &&
        data?.map((e, i) => {
          const normal = e.state === "Online",
            progress = [
              "Checking",
              "Initializing",
              "Verifying",
              "Authenticating",
            ].includes(e.state);
          const Icon = normal
            ? CircleCheck
            : progress
              ? RefreshCw
              : e.state === "Paused"
                ? Pause
                : CircleAlert;
          return (
            <div key={i}>
              {(!i || date(data[i - 1].ts) !== date(e.ts)) && (
                <h3>{date(e.ts)}</h3>
              )}
              <div
                className="log-line"
                data-tone={
                  normal
                    ? "ok"
                    : progress || e.state === "Paused"
                      ? "neutral"
                      : "warn"
                }
              >
                <time dateTime={new Date(e.ts * 1000).toISOString()}>
                  {time(e.ts)}
                </time>
                <span className="log-icon">
                  <Icon />
                </span>
                <b>{t(...pair(states, e.state))}</b>
                <p>{translate(t, e.detail)}</p>
              </div>
            </div>
          );
        })}
      {more &&
        data?.map((e, i) => (
          <div className="event" key={i}>
            <span className={"dot " + e.state} />
            <b>{t(...pair(states, e.state))}</b>
            <span>{translate(t, e.detail)}</span>
            <time>{time(e.ts, !more)}</time>
          </div>
        ))}
      <Confirm
        t={t}
        show={clear}
        title={t("清空历史数据？", "Clear history?")}
        description={t(
          "将删除所有活动记录、在线率、断网和认证统计，无法恢复。账号设置和认证冷却不受影响。",
          "Deletes all activity, availability, outage and sign-in statistics permanently. Account and cooldown settings are preserved.",
        )}
        cancel={() => setClear(false)}
        confirm={() => {
          setClear(false);
          setFilter("");
          void run({ op: "clear" });
        }}
      />
    </section>
  );
}
export function Diagnostics(props: GuidedProps) {
  const { s, t, busy, run } = props;
  const d = s.diagnostics;
  const flag = (value?: boolean) =>
    value == null ? "—" : value ? t("是", "Yes") : t("否", "No");
  const results: Record<string, string> = {
    ok: t("通过", "Passed"),
    dns: t("DNS 失败", "DNS failed"),
    timeout: t("超时", "Timed out"),
    transport: t("连接失败", "Connection failed"),
    srun: t("深澜 IPv4 重定向", "Srun IPv4 redirect"),
    portal: t("校园网登录页", "Campus portal"),
    redirect: t("未知跳转", "Unknown redirect"),
    response: t("响应异常", "Unexpected response"),
    skipped: t("跳过或取消", "Skipped or cancelled"),
  };
  const paths: Record<string, string> = {
    resolved: t("使用解析地址", "Resolved address"),
    dns: t(
      "域名解析失败，尝试校内备用地址",
      "DNS failed, tried campus fallback",
    ),
    virtual: t(
      "过滤虚拟地址后尝试校内备用地址",
      "Virtual address filtered, tried campus fallback",
    ),
    timeout: t(
      "连接超时后尝试校内备用地址",
      "Connection timed out, tried campus fallback",
    ),
    transport: t(
      "连接失败后尝试校内备用地址",
      "Connection failed, tried campus fallback",
    ),
    unknown: t("未确认", "Unknown"),
  };
  const sessions: Record<string, string> = {
    verified: t(
      "已核实认证入口和本机地址",
      "Portal and local address verified",
    ),
    limited: t("查询受限，暂停登录", "Rate limited, login paused"),
    online: t("已认证", "Active"),
    offline: t("已离线", "Offline"),
    conflict: t("会话状态冲突", "Conflicting session fields"),
    unverified: t("离线，认证入口未核实", "Offline, portal unverified"),
    mismatch: t("地址或区域冲突", "Address or zone mismatch"),
    skipped: t("未查询", "Skipped"),
    unknown: t("未确认", "Unknown"),
  };
  const canTrust =
    s.zone === "teaching" &&
    s.network_id &&
    ["online", "offline"].includes(d?.session ?? "");
  const count = s.trusted_count ?? 0;
  const checking = s.state === "Checking";
  const unknown = t("未确认", "Unknown");
  const dns = [
    d?.adapter_dns && t("网卡", "Adapter"),
    d?.system_dns && t("系统", "System"),
  ]
    .filter(Boolean)
    .join(" + ");
  const dnsIssue =
    s.state === "DnsFailure" ||
    d?.primary === "dns" ||
    d?.secondary === "dns" ||
    d?.retry === "dns" ||
    d?.campus_path === "dns";
  const probes = [
    [t("主探测", "Primary probe"), d?.primary],
    [t("备用探测", "Backup probe"), d?.secondary],
    [t("外网重试", "Internet retry"), d?.retry],
  ] as const;
  const links = [
    {
      icon: ShieldCheck,
      label: t("校园认证", "Campus session"),
      value: sessions[d?.session ?? ""] ?? unknown,
      tone:
        d?.session === "online"
          ? "ok"
          : !d?.session || ["unknown", "skipped"].includes(d.session)
            ? "neutral"
            : "warn",
    },
    {
      icon: Server,
      label: t("DNS 解析", "DNS lookup"),
      hint: dns,
      value:
        s.state === "DnsFailure"
          ? t("解析失败", "Failed")
          : dnsIssue
            ? t("部分失败", "Partial failure")
            : dns
              ? t("已解析", "Resolved")
              : unknown,
      tone: dnsIssue ? "warn" : dns ? "ok" : "neutral",
    },
    {
      icon: Globe,
      label: t("外网连接", "Internet"),
      hint: d?.via_tunnel ? t("隧道", "Tunnel") : null,
      value: d?.via_tunnel
        ? t("隧道可达", "Via tunnel")
        : d?.internet == null
          ? unknown
          : d.internet
            ? t("可达", "Reachable")
            : t("未通过", "Not verified"),
      tone:
        d?.via_tunnel || d?.internet
          ? "ok"
          : d?.internet == null
            ? "neutral"
            : "warn",
    },
  ];
  const groups = [
    {
      title: t("校园网络", "Campus network"),
      icon: ShieldCheck,
      rows: [
        [t("网络区域", "Zone"), t(...pair(zones, s.zone))],
        [
          t("学校站点连接方式", "Campus connection"),
          paths[d?.campus_path ?? ""],
        ],
        [
          t("尝试学校 HTTPS 备用地址", "Campus HTTPS fallback attempted"),
          flag(d?.campus_fallback),
        ],
        [t("检测到网络标识", "Network identified"), flag(!!s.network_id)],
        [
          t("账号配置", "Account"),
          s.configured ? t("已配置", "Ready") : t("待配置", "Not set"),
        ],
      ],
    },
    {
      title: t("路由与代理", "Routing and proxy"),
      icon: Route,
      rows: [
        [t("绑定物理网卡", "Physical adapter selected"), flag(d?.physical)],
        [t("虚拟网卡为默认路由", "Virtual default route"), flag(d?.tunnel)],
        [t("Windows 手动代理", "Windows manual proxy"), flag(d?.proxy)],
        [
          t("默认路由外网可达", "Default route reachable"),
          flag(d?.default_route),
        ],
        [
          t("守护直连外网可达", "Direct Internet reachable"),
          flag(d?.via_tunnel ? false : d?.internet),
        ],
        [
          t("通过隧道验证外网", "Internet verified via tunnel"),
          flag(d?.via_tunnel),
        ],
      ],
    },
    {
      title: t("DNS 解析详情", "DNS details"),
      icon: Server,
      rows: [
        [t("DNS 解析来源", "DNS source"), dns],
        [
          t("近期地址", "Recent address"),
          d?.recent
            ? t("尝试近期地址", "Recent address tried")
            : flag(d?.recent),
        ],
        [
          t("虚拟地址", "Virtual addresses"),
          d?.fake ? t("过滤 Fake-IP", "Fake-IP filtered") : flag(d?.fake),
        ],
      ],
    },
  ];
  return (
    <>
      <section className="card diagnosis">
        <div className="row diag-top">
          <div>
            <h2 aria-live="polite">
              <span className={"dot " + s.state} />
              {t(...pair(states, s.state))}
            </h2>
            <p>
              {t("上次检测", "Last check")} {time(s.last_check, true)}
              {s.latency_ms != null && " · " + s.latency_ms + " ms"}
            </p>
          </div>
          <div className="flex flex-wrap gap-2">
            <button disabled={busy} onClick={() => run({ op: "export" })}>
              <Download />
              {t("导出脱敏报告", "Export report")}
            </button>
            <button
              className="primary"
              disabled={busy || checking}
              onClick={() => run({ op: "doctor" })}
            >
              <ScanLine />
              {checking
                ? t("检测中…", "Checking…")
                : t("运行诊断", "Run diagnostics")}
            </button>
          </div>
        </div>
        <div className="diag-links">
          {links.map(({ icon: Icon, label, value, tone, hint }) => (
            <div key={label} data-tone={tone}>
              <span className="diag-icon">
                <Icon />
              </span>
              <div>
                <p>{label}</p>
                <strong>
                  {tone === "ok" ? (
                    <span className="ok-check" title={value}>
                      <Check aria-hidden />
                      <span className="sr-only">{value}</span>
                      {hint}
                    </span>
                  ) : (
                    value
                  )}
                </strong>
              </div>
            </div>
          ))}
        </div>
        {s.detail &&
          !(
            s.state === "Online" &&
            s.detail === "Teaching session and Internet verified" &&
            links.every((x) => x.tone === "ok")
          ) && <p className="diag-description">{translate(t, s.detail)}</p>}
      </section>
      <Guidance {...props} />
      <section className="card probe-list">
        <h2>
          <Activity />
          {t("外网探测", "Internet probes")}
        </h2>
        {probes.map(([label, result]) => {
          const passed = result === "ok",
            skipped = !result || result === "skipped";
          return (
            <div key={label} className="row">
              <span>{label}</span>
              <span
                className="probe-result"
                title={results[result ?? ""] ?? t("暂无结果", "No result")}
                data-tone={skipped ? "neutral" : passed ? "ok" : "warn"}
              >
                {!skipped && (passed ? <CircleCheck /> : <CircleAlert />)}
                {skipped && <span aria-hidden>—</span>}
                <span className={passed || skipped ? "sr-only" : undefined}>
                  {results[result ?? ""] ?? t("暂无结果", "No result")}
                </span>
              </span>
            </div>
          );
        })}
      </section>
      <section className="card diag-details">
        {groups.map(({ title, icon: Icon, rows }) => (
          <details key={title}>
            <summary>
              <Icon />
              {title}
              <ChevronDown />
            </summary>
            <dl>
              {rows.map(([label, value]) => (
                <div key={label}>
                  <dt>{label}</dt>
                  <dd>{value || "—"}</dd>
                </div>
              ))}
            </dl>
          </details>
        ))}
      </section>
      <section className="card stack">
        <h2>
          {t("教学区可信网络", "Trusted teaching networks")} · {count}
        </h2>
        <p>
          {count
            ? t(
                "仅允许在已记住的教学区网络登录。清空后恢复默认。",
                "Sign-in is limited to remembered teaching networks. Clear to restore defaults.",
              )
            : t(
                "默认自动核验校园网。记住首个网络后，教学区登录将限制在可信列表内。",
                "Remember a verified network to limit teaching sign-in to your list.",
              )}
        </p>
        <div className="flex gap-2">
          <button
            disabled={busy || !canTrust || s.trusted}
            onClick={() =>
              run({ op: "trust_teaching", network_id: s.network_id })
            }
          >
            {s.trusted
              ? t("当前网络可信", "Network remembered")
              : t("记住当前网络", "Remember network")}
          </button>
          {count > 0 && (
            <button
              disabled={busy}
              onClick={() => run({ op: "clear_teaching_trust" })}
            >
              {t("清空并解除限制", "Clear and remove restriction")}
            </button>
          )}
        </div>
      </section>
      <p className="diag-note">
        {t(
          "运行诊断不会提交账号或密码。导出的报告不含账号、地址或网络标识。",
          "Diagnostics never submit credentials. Reports exclude accounts, addresses and network identifiers.",
        )}
      </p>
    </>
  );
}
