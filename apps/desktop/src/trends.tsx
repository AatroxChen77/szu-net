import { useState, useEffect } from "react";
import {
  AreaChart,
  Area,
  CartesianGrid,
  XAxis,
  YAxis,
  Tooltip,
  ResponsiveContainer,
} from "recharts";
import { Metric } from "./views";
import {
  duration,
  localRange,
  rpc,
  ratio,
  percentage,
  states,
  type Stats,
  type T,
} from "./model";
export default function Trends({ t }: { t: T }) {
  const [days, setDays] = useState(7),
    [from, setFrom] = useState(""),
    [to, setTo] = useState("");
  const [data, setData] = useState<Stats>(),
    [err, setErr] = useState(false);
  const range = localRange(from, to);
  useEffect(() => {
    let active = true;
    setData(undefined);
    setErr(false);
    if (days || range)
      rpc<Stats>({ op: "stats", days: days || 90, ...(days ? {} : range) })
        .then((d) => {
          if (active) setData(d);
        })
        .catch(() => {
          if (active) setErr(true);
        });
    return () => {
      active = false;
    };
  }, [days, from, to]);
  return (
    <>
      <div className="flex gap-2 items-center flex-wrap">
        {[1, 7, 30, 90, 0].map((n) => (
          <button key={n} aria-pressed={days === n} onClick={() => setDays(n)}>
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
              onChange={(e) => setFrom(e.target.value)}
            />
            <input
              type="date"
              aria-label={t("结束", "To")}
              value={to}
              onChange={(e) => setTo(e.target.value)}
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
          <div className="grid grid-cols-3 gap-3">
            <Metric
              label={t("在线率", "Availability")}
              value={percentage(data)}
            />
            <Metric label={t("中断次数", "Outages")} value={data.outages} />
            <Metric
              label={t("认证尝试", "Sign-in attempts")}
              value={data.attempts}
            />
          </div>
          <div className="card stack">
            <h2>{t("每日在线率", "Daily availability")}</h2>
            {data.known_secs ? (
              <ResponsiveContainer width="100%" height={170}>
                <AreaChart
                  data={data.daily.map((x) => ({ ...x, pct: ratio(x) }))}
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
                    domain={[0, 100]}
                    unit="%"
                    fontSize={11}
                    stroke="var(--muted)"
                  />
                  <Tooltip contentStyle={{ background: "var(--panel)" }} />
                  <Area
                    type="linear"
                    name={t("在线率", "Availability")}
                    unit="%"
                    dataKey="pct"
                    dot
                    stroke="#8461de"
                    fill="#9973ef"
                    isAnimationActive={false}
                  />
                </AreaChart>
              </ResponsiveContainer>
            ) : (
              <p>{t("还没有可用的检测记录。", "No measurements yet.")}</p>
            )}
            <p>
              {t(
                "在线率仅按已知时长计算。",
                "Availability excludes unknown time.",
              )}
            </p>
            <div className="row">
              {t("已知 / 未知时长", "Known / unknown")}
              <span>
                {duration(data.known_secs)} / {duration(data.unknown_secs)}
              </span>
            </div>
            <div className="row">
              {t("平均恢复时间", "Mean recovery time")}
              <span>{duration(data.avg_recovery_secs)}</span>
            </div>
            {Object.entries(data.faults ?? {}).map(([state, count]) => (
              <div className="row" key={state}>
                {t(states[state]?.[0] ?? state, states[state]?.[1] ?? state)}
                <span>
                  {count} {t("次检测", "observations")}
                </span>
              </div>
            ))}
          </div>
        </>
      )}
    </>
  );
}
