import { QualityView } from "./quality";
import { useState, useEffect } from "react";
import {
  BarChart,
  Bar,
  CartesianGrid,
  XAxis,
  YAxis,
  Tooltip,
  ResponsiveContainer,
} from "recharts";
import { Activity } from "lucide-react";
import {
  duration,
  localRange,
  rpc,
  fraction,
  monitored,
  percentage,
  states,
  type Stats,
  type T,
} from "./model";
export default function Trends({ t }: { t: T }) {
  const [days, setDays] = useState(7),
    [from, setFrom] = useState(""),
    [to, setTo] = useState("");
  const [page, change] = useState(0);
  const [data, setData] = useState<Stats>(),
    [err, setErr] = useState(false);
  const range = localRange(from, to);
  useEffect(() => {
    let active = true;
    setData(undefined);
    setErr(false);
    if (!days && !range) return;
    let timer: ReturnType<typeof setTimeout>;
    async function refresh() {
      try {
        const next = await rpc<Stats>({
          op: "stats",
          page,
          days: days || 90,
          ...(days ? {} : range),
        });
        if (active) {
          setData(next);
          setErr(false);
        }
      } catch {
        if (active) setErr(true);
      }
      if (active) timer = setTimeout(refresh, 60000);
    }
    void refresh();
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [days, from, to, page]);
  const series = [
    ["online", t("验证在线", "Verified online"), "#16a085"],
    ["uncertain", t("探测异常", "Inconclusive"), "#e59c30"],
    ["offline", t("确认离线", "Offline"), "#dc5265"],
    ["gap", t("无记录", "Unobserved"), "#99adbf"],
  ] as const;
  const totals = (x: Stats["daily"][number] | Stats) => ({
    online: x.online_secs,
    uncertain: x.uncertain_secs ?? 0,
    offline: x.known_secs - x.online_secs,
    gap: x.unknown_secs ?? 0,
  });
  const maxDay = Math.max(
    0,
    ...(data?.daily ?? []).map((x) => monitored(x) + (x.unknown_secs ?? 0)),
  );
  const fullScale = maxDay >= 18 * 3600 && maxDay <= 86400;
  const faults =
    (data?.faults?.DnsFailure ?? 0) + (data?.faults?.Degraded ?? 0);
  return (
    <>
      <div className="period">
        {[1, 7, 30, 90, 0].map((n) => (
          <button
            key={n}
            aria-pressed={days === n}
            onClick={() => {
              change(0);
              setDays(n);
            }}
          >
            {n === 1
              ? t("今天", "Today")
              : n
                ? n + t(" 天", " days")
                : t("自定义", "Custom")}
          </button>
        ))}
        {!days && (
          <>
            <input
              type="date"
              aria-label={t("开始", "From")}
              value={from}
              onChange={(e) => {
                change(0);
                setFrom(e.target.value);
              }}
            />
            <input
              type="date"
              aria-label={t("结束", "To")}
              value={to}
              onChange={(e) => {
                change(0);
                setTo(e.target.value);
              }}
            />
          </>
        )}
      </div>
      {!days && !range ? (
        <p>{t("请选择不超过 90 天的日期范围。", "Choose up to 90 days.")}</p>
      ) : err ? (
        <p role="alert">{t("统计读取失败", "Could not load statistics")}</p>
      ) : !data ? (
        <p>{t("读取中…", "Loading…")}</p>
      ) : (
        <>
          <div className="kpis">
            {(
              [
                [
                  t("验证在线率", "Verified uptime"),
                  percentage(data),
                  data.online_secs,
                  monitored(data),
                  "var(--solid)",
                ],
                [
                  t("监测覆盖率", "Coverage"),
                  fraction(
                    monitored(data),
                    monitored(data) + data.unknown_secs,
                  ),
                  monitored(data),
                  monitored(data) + data.unknown_secs,
                  "#548ad9",
                ],
              ] as const
            ).map(([label, value, n, d, color]) => (
              <div className="card kpi" key={label}>
                <div>
                  <p>{label}</p>
                  <strong>{value}</strong>
                </div>
                <span
                  aria-hidden
                  style={{
                    background:
                      "conic-gradient(" +
                      color +
                      " " +
                      (d ? (100 * n) / d : 0) +
                      "%,var(--line) 0)",
                  }}
                />
              </div>
            ))}
            <div className="card kpi">
              <div>
                <p>{t("确认中断次数", "Confirmed outages")}</p>
                <strong>{data.outages}</strong>
              </div>
              <Activity aria-hidden />
            </div>
          </div>
          <div className="card stack daily">
            <h2>{t("每日连接时长", "Daily connectivity")}</h2>
            {faults > 0 && !data.uncertain_secs && data.unknown_secs > 0 && (
              <p>
                {t(
                  "有异常记录缺少持续时间，在线率仅反映有计时的数据。",
                  "Some failures have no measured duration. Uptime covers timed intervals only.",
                )}
              </p>
            )}
            {monitored(data) ? (
              <ResponsiveContainer width="100%" height={166}>
                <BarChart
                  data={data.daily.map((x) => ({ day: x.day, ...totals(x) }))}
                  margin={{ top: 10, right: 15, left: -10, bottom: 0 }}
                >
                  <CartesianGrid vertical={false} stroke="var(--line)" />
                  <XAxis
                    tickFormatter={(d) => String(d).slice(-5)}
                    dataKey="day"
                    fontSize={11}
                    stroke="var(--muted)"
                  />
                  <YAxis
                    domain={fullScale ? [0, 86400] : undefined}
                    ticks={
                      fullScale ? [0, 21600, 43200, 64800, 86400] : undefined
                    }
                    allowDecimals={false}
                    tickFormatter={(v: number) =>
                      v === 0 && fullScale
                        ? "0h"
                        : v >= 3600
                          ? +(v / 3600).toFixed(1) + "h"
                          : v >= 60
                            ? +(v / 60).toFixed(1) + "m"
                            : v + "s"
                    }
                    fontSize={11}
                    stroke="var(--muted)"
                  />
                  <Tooltip
                    formatter={(v) => duration(Number(v))}
                    contentStyle={{ background: "var(--panel)" }}
                  />
                  {series.map(([key, name, color]) => (
                    <Bar
                      key={key}
                      name={name}
                      dataKey={key}
                      fill={color}
                      stackId="time"
                      maxBarSize={36}
                      isAnimationActive={false}
                    />
                  ))}
                </BarChart>
              </ResponsiveContainer>
            ) : (
              <p>{t("还没有可用的检测记录。", "No measurements yet.")}</p>
            )}
            <div className="durations">
              {series.map(([key, name, color]) => (
                <div key={key}>
                  <p>
                    <i style={{ background: color }} />
                    {name}
                  </p>
                  <strong>{duration(totals(data)[key])}</strong>
                </div>
              ))}
            </div>
            <div className="counts">
              <span>
                {t("平均恢复时间", "Mean recovery time")}{" "}
                <b>{duration(data.avg_recovery_secs)}</b>
              </span>
              <span>
                {t("认证尝试", "Sign-in attempts")} <b>{data.attempts}</b>
              </span>
              <span>
                {t("DNS 与连接异常", "DNS / degraded checks")} <b>{faults}</b>
              </span>
            </div>
            <details>
              <summary>
                {t(
                  "统计口径与异常明细",
                  "How metrics are calculated and fault details",
                )}
              </summary>
              <p>
                {t(
                  "覆盖率按所选时间计算。验证在线率为在线时长占监测时长的比例，监测时长包含探测异常和确认离线。",
                  "Coverage uses the selected period. Verified uptime divides online time by monitored time, including inconclusive and offline intervals.",
                )}
              </p>
              {data.unknown_secs > 0 && (
                <p>
                  {t(
                    "无记录包括暂停、休眠、监测开始前和旧版未计时的区间。旧版的异常次数仍会显示，无法还原的时长不参与在线率计算。",
                    "Unobserved time includes pauses, sleep, time before monitoring and gaps in older versions. Historical failures without durations count as events only.",
                  )}
                </p>
              )}
              <p>
                {t(
                  "DNS 异常和连接不稳定按次记录，连续重试可能属于同一次故障。仅从在线转为无网络或需要认证时计一次确认中断。",
                  "DNS failures and degraded checks include retries. A confirmed outage starts when an online connection loses its network or requires sign-in.",
                )}
              </p>
              {Object.entries(data.faults ?? {}).map(([state, count]) => (
                <div className="row" key={state}>
                  {t(states[state]?.[0] ?? state, states[state]?.[1] ?? state)}
                  <span>
                    {count} {t("次检测", "observations")}
                  </span>
                </div>
              ))}
            </details>
          </div>
          {data.quality && <QualityView data={data} t={t} change={change} />}
        </>
      )}
    </>
  );
}
