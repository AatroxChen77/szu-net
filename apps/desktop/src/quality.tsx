import { CircleCheck } from "lucide-react";
import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  LineChart,
  Line,
  CartesianGrid,
  XAxis,
  YAxis,
  Tooltip,
  ResponsiveContainer,
  Legend,
} from "recharts";
import { duration, fraction, time, type Stats, type T } from "./model";

type Latency = { mean: number; p95: number; count: number } | null;
export type Quality = {
  from: number;
  to: number;
  gap_count?: number;
  gaps?: [number, number][];
  timeline_start: number;
  timeline: [number, number, number][];
  longest: number;
  latency: Latency;
  auto_attempts: number;
  auto_successes: number;
  versions: {
    version: string;
    monitored: number;
    online: number;
    latency: Latency;
    attempts: number;
    successes: number;
  }[];
  page: number;
  issue_count: number;
  issues: {
    start: number;
    end: number;
    recovered: boolean;
    causes: string[];
    version: string;
  }[];
};
const ms = (n?: number) => (n == null ? "—" : Math.round(n) + " ms");
const short = (s: number) => time(s, true).slice(-8);
export function QualityView({
  data,
  t,
  change,
}: {
  data: Stats;
  t: T;
  change: (p: number) => void;
}) {
  const q = data.quality!;
  const [index, select] = useState<number>();
  const [saving, save] = useState(false);
  const [message, show] = useState("");
  const slot = Math.min(index ?? q.timeline.length - 1, q.timeline.length - 1);
  const start = q.timeline_start + slot * 3600;
  const end = Math.min(start + 3600, q.to);
  const breakdown = (a: number[], seconds: number) => [
    a[1],
    a[2],
    a[0],
    Math.max(0, seconds - a[0] - a[1] - a[2]),
  ];
  const colors = ["#16a085", "#e59c30", "#dc5265", "#99adbf"];
  const names = [
    t("在线", "Online"),
    t("异常", "Uncertain"),
    t("离线", "Offline"),
    t("无记录", "Unobserved"),
  ];
  const causes: Record<string, string> = {
    dns: t("DNS 解析失败", "DNS failure"),
    network: t("网络断开", "No network"),
    portal: t("需要校园网认证", "Campus sign-in required"),
    degraded: t("连接不稳定", "Degraded"),
  };
  async function download() {
    save(true);
    show("");
    try {
      const done = await invoke<boolean>("export_stats", {
        from: q.from,
        to: q.to,
      });
      if (done) show(t("已保存统计报告", "Report saved"));
    } catch {
      show(
        t(
          "导出失败，请检查保存位置并重试。",
          "Export failed. Check the destination and retry.",
        ),
      );
    } finally {
      save(false);
    }
  }
  return (
    <>
      {!!q.gaps?.length && (
        <section className="card stack">
          <div className="row">
            <h2>{t("未监测时段", "Monitoring gaps")}</h2>
            <strong>{duration(data.unknown_secs)}</strong>
          </div>
          <p>
            {t(
              "总时长包含所有空白。以下列出至少 5 分钟的时段，最多显示最近 10 段。期间网络状态未知，不计为断网。",
              "Total includes all gaps. Showing up to 10 recent gaps of at least 5 minutes. Connectivity was unknown during these periods.",
            )}
          </p>
          <details>
            <summary className="cursor-pointer">
              {t("查看时段", "View intervals")} ({q.gap_count})
            </summary>
            {q.gaps.map(([a, b]) => (
              <div className="row" key={a}>
                <span>
                  {time(a, true)} – {time(b, true)}
                </span>
                <strong>{duration(b - a)}</strong>
              </div>
            ))}
          </details>
        </section>
      )}
      <section className="card stack">
        <div className="row">
          <h2>{t("最近 24 小时", "Last 24 hours")}</h2>
          <button disabled={saving || q.to <= q.from} onClick={download}>
            {saving
              ? t("导出中…", "Saving…")
              : t("导出统计 JSON", "Export JSON")}
          </button>
        </div>
        {message && <p role="status">{message}</p>}
        <p>
          {t(
            "截至所选时段末尾，点击色块查看每小时明细。",
            "Ends at the selected range boundary. Select an hour for details.",
          )}
        </p>
        {slot >= 0 && (
          <>
            <div className="quality-strip">
              {q.timeline.map((a, i) => {
                const ts = q.timeline_start + 3600 * i;
                const seconds = Math.min(3600, q.to - ts);
                const label = time(ts, true) + " – " + short(ts + seconds);
                return (
                  <button
                    key={ts}
                    data-issue={a[0] > 0 || a[2] > 0}
                    aria-pressed={slot === i}
                    title={label}
                    aria-label={
                      label +
                      (a[0] > 0 || a[2] > 0
                        ? t(" · 存在异常", " · Interrupted or inconclusive")
                        : "")
                    }
                    onClick={() => select(i)}
                  >
                    {breakdown(a, seconds).map((v, j) => (
                      <span
                        key={j}
                        style={{
                          background: colors[j],
                          height: (v * 100) / seconds + "%",
                        }}
                      />
                    ))}
                  </button>
                );
              })}
            </div>
            <div className="row text-xs">
              <span>{time(q.timeline_start, true)}</span>
              <span>{time(q.to, true)}</span>
            </div>
            <strong>
              {time(start, true)} – {short(end)}
            </strong>
            <div className="flex gap-3 flex-wrap text-xs">
              {breakdown(q.timeline[slot], end - start).map((v, j) => (
                <span key={j}>
                  <span style={{ color: colors[j] }}>● </span>
                  {names[j]} {duration(v)}
                </span>
              ))}
            </div>
          </>
        )}
        <div className="row">
          {t("最长连续在线", "Longest online streak")}
          <strong>{duration(q.longest)}</strong>
        </div>
        <div className="row">
          {t("自动重连成功率", "Verified automatic recovery")}
          <strong>
            {fraction(q.auto_successes, q.auto_attempts)} · {q.auto_successes} /{" "}
            {q.auto_attempts}
          </strong>
        </div>
        <p>
          {t(
            "仅统计自动认证尝试，登录获接受后，30 秒内在同一物理网络首次复检在线才计成功。暂无尝试时显示 —。",
            "Counts automatic attempts only. Success requires an online first recheck on the same physical network within 30 seconds of acceptance. A dash means no attempts.",
          )}
        </p>
      </section>
      <section className="card stack">
        <div className="row">
          <h2>{t("故障记录", "Incidents")}</h2>
          <strong>{q.issue_count}</strong>
        </div>
        <p>
          {t(
            "连续异常合并显示。时间按所选范围截取，未确认恢复的区间截至最后一次观测。",
            "Consecutive failures are grouped. Intervals are clipped to the range and end at the last observation if recovery was not verified.",
          )}
        </p>
        {!q.issue_count && (
          <p>{t("暂无已计时的故障。", "No timed incidents.")}</p>
        )}
        {q.issues.map((x, i) => (
          <div key={i} className="quality-event">
            <div className="row">
              <strong>{x.causes.map((c) => causes[c] ?? c).join(" · ")}</strong>
              <span>{duration(x.end - x.start)}</span>
            </div>
            <div className="row text-xs">
              <span>
                {time(x.start, true)} – {time(x.end, true)}
              </span>
              <span>
                {x.recovered ? (
                  <CircleCheck
                    className="recovered"
                    aria-label={t("已恢复", "Recovered")}
                  />
                ) : (
                  t("恢复未确认", "Unconfirmed")
                )}{" "}
                · {x.version}
              </span>
            </div>
          </div>
        ))}
        {q.issue_count > 100 && (
          <div className="row">
            <button disabled={!q.page} onClick={() => change(q.page - 1)}>
              {t("上一页", "Previous")}
            </button>
            {q.page + 1} / {Math.ceil(q.issue_count / 100)}
            <button
              disabled={(q.page + 1) * 100 >= q.issue_count}
              onClick={() => change(q.page + 1)}
            >
              {t("下一页", "Next")}
            </button>
          </div>
        )}
      </section>
      <section className="card stack">
        <h2>{t("每日探测耗时", "Daily probe duration")}</h2>
        <div className="row">
          {t("平均 / P95", "Mean / P95")}
          <strong>
            {ms(q.latency?.mean)} / {ms(q.latency?.p95)}
          </strong>
        </div>
        {q.latency && (
          <ResponsiveContainer width="100%" height={190}>
            <LineChart
              data={data.daily.map((x) => ({
                day: x.day,
                mean:
                  x.latency?.mean == null ? null : Math.round(x.latency.mean),
                p95: x.latency?.p95 ?? null,
              }))}
            >
              <CartesianGrid vertical={false} stroke="var(--line)" />
              <XAxis
                tickFormatter={(v) => String(v).slice(-5)}
                dataKey="day"
                fontSize={11}
              />
              <YAxis fontSize={11} />
              <Tooltip contentStyle={{ background: "var(--panel)" }} />
              <Legend />
              <Line
                dataKey="mean"
                name={t("平均", "Mean")}
                unit=" ms"
                stroke="#16a085"
                isAnimationActive={false}
              />
              <Line
                dataKey="p95"
                name="P95"
                unit=" ms"
                stroke="#548ad9"
                isAnimationActive={false}
              />
            </LineChart>
          </ResponsiveContainer>
        )}
        <p>
          {t(
            "仅含验证在线的完整检测耗时，包括解析与会话核验。P95 表示 95% 的样本不超过该值。",
            "Online checks only, including DNS and session verification. 95% of samples finish within the P95 value.",
          )}{" "}
          · {q.latency?.count ?? 0} {t("个样本", "samples")}
        </p>
      </section>
      <section className="card stack">
        <h2>{t("版本对比", "Version comparison")}</h2>
        <p>
          {t(
            "版本、故障明细、耗时和自动重连从 beta.7 起记录。旧版数据仅参与原有时长和次数统计。",
            "Version, incident, latency and automatic recovery details start with beta.7. Legacy data contributes only to historical durations and counts.",
          )}
        </p>
        {q.versions.map((v) => (
          <div className="quality-event" key={v.version}>
            <div className="row">
              <strong>{v.version}</strong>
              <span>
                {t("验证在线率", "Verified uptime")}{" "}
                {fraction(v.online, v.monitored)}
              </span>
            </div>
            <div className="flex flex-wrap gap-3 text-xs">
              <span>
                {t("监测", "Monitored")} {duration(v.monitored)}
              </span>
              <span>P95 {ms(v.latency?.p95)}</span>
              <span>
                {t("自动重连", "Auto recovery")} {v.successes} / {v.attempts}
              </span>
            </div>
          </div>
        ))}
      </section>
    </>
  );
}
