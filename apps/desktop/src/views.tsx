import { useState, type ReactNode } from "react";

import {
  Activity,
  ArrowRight,
  Clock3,
  Globe,
  KeyRound,
  Pause,
  Play,
  RefreshCw,
  Timer,
  Trash2,
  Wifi,
  WifiOff,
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
export function Overview({ s, t, busy, run }: Props) {
  const online = s.state === "Online",
    paused = !s.active,
    locked = s.state === "CredentialsInvalid",
    cooldown = s.state === "Backoff" && s.auth_retry_at;
  return (
    <>
      <section className="hero">
        <div className="aura" aria-hidden>
          {online ? <Wifi /> : paused ? <Pause /> : <WifiOff />}
        </div>
        <div className="flex items-center gap-2">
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
              ? t("请在设置中更新账号或密码后再认证。", "Update your account or password in Settings.")
              : t("最早可再次认证", "Next sign-in allowed at") + " " + time(s.auth_retry_at ?? null, true)}
          </p>
        )}
        <div className="flex gap-2 flex-wrap relative">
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
      </section>
      <div className="grid grid-cols-3 gap-3">
        <Metric
          icon={<Clock3 />}
          label={t("本次在线", "Session")}
          value={duration(
            s.online_since ? Date.now() / 1000 - s.online_since : null,
          )}
        />
        <Metric
          icon={<Activity />}
          label={t("网络延迟", "Latency")}
          value={s.latency_ms === null ? "—" : s.latency_ms + " ms"}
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
    [filter, setFilter] = useState("");
  const data = entries?.filter((e) => !filter || e.state === filter);
  return (
    <section className="card">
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
          <div className="flex gap-2">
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
            <button disabled={busy} onClick={() => setClear(true)}>
              <Trash2 />
              {t("清空", "Clear")}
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
      {data?.map((e, i) => (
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
        description={t("此操作无法撤销。", "This cannot be undone.")}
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
export function Diagnostics({ s, t, busy, run }: Props) {
  return (
    <section className="card stack">
      <h2>
        <Globe />
        {t("连接诊断", "Connectivity")}
      </h2>
      {[
        [t("检测状态", "State"), t(...pair(states, s.state))],
        [t("检测详情", "Details"), translate(t, s.detail)],
        [t("上次检测", "Last check"), time(s.last_check, true)],
        [t("网络区域", "Zone"), t(...pair(zones, s.zone))],
        [
          t("检测到网络标识", "Network identified"),
          s.network_id ? t("是", "Yes") : t("否", "No"),
        ],
        [
          t("账号配置", "Account"),
          s.configured ? t("已配置", "Ready") : t("待配置", "Not set"),
        ],
      ].map(([key, v]) => (
        <div key={key} className="row">
          {key}
          <p>{v || "—"}</p>
        </div>
      ))}
      <p>
        {t(
          "诊断仅检测连接，不会提交账号或密码。脱敏报告仅包含版本、状态、区域、检测时间和延迟。",
          "Diagnostics do not submit credentials. The sanitized report includes only version, state, zone, check time and latency.",
        )}
      </p>
      <div className="flex gap-2">
        <button
          className="primary"
          disabled={busy}
          onClick={() => run({ op: "doctor" })}
        >
          {t("运行诊断", "Run diagnostics")}
        </button>
        <button disabled={busy} onClick={() => run({ op: "export" })}>
          {t("导出脱敏报告", "Export report")}
        </button>
      </div>
    </section>
  );
}
