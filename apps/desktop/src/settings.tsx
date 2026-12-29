import { useState, useLayoutEffect, type ReactNode } from "react";
import * as Switch from "@radix-ui/react-switch";
import * as Dialog from "@radix-ui/react-dialog";
import { open } from "@tauri-apps/plugin-dialog";
import { FolderInput, ShieldCheck, X, Timer } from "lucide-react";
import { zones, type Snapshot, type Request, type T } from "./model";

type Props = {
  s: Snapshot;
  t: T;
  busy: boolean;
  run: (r: Request) => Promise<boolean>;
  welcome: boolean;
  done: () => void;
  dirty: (value: boolean) => void;
};

export function Toggle({
  icon,
  label,
  value,
  onChange,
  disabled = false,
}: {
  icon?: ReactNode;
  label: string;
  value: boolean;
  onChange: (v: boolean) => void;
  disabled?: boolean;
}) {
  return (
    <label className="row">
      <span className="toggle-label">
        {icon}
        {label}
      </span>
      <Switch.Root
        aria-label={label}
        checked={value}
        onCheckedChange={onChange}
        disabled={disabled}
        className="switch"
      >
        <Switch.Thumb />
      </Switch.Root>
    </label>
  );
}

export function Account({ s, t, busy, run, welcome, done, dirty }: Props) {
  const [user, setUser] = useState(s.username),
    [pass, setPass] = useState(""),
    [zone, setZone] = useState(s.config.zone),
    [remember, setRemember] = useState(s.remember ?? false),
    [guard, setGuard] = useState(s.config.auto_guard);
  const [consent, setConsent] = useState(s.config.dorm_network),
    [warn, setWarn] = useState<string | null>(null);
  const [pickFailed, setPickFailed] = useState(false);
  const changed =
    !!pass ||
    user.trim() !== s.username ||
    zone !== s.config.zone ||
    remember !== s.remember ||
    consent !== s.config.dorm_network ||
    (welcome && guard !== s.config.auto_guard);
  useLayoutEffect(() => {
    dirty(changed);
    return () => dirty(false);
  }, [changed, dirty]);
  const approved = !!s.network_id && consent === s.network_id;
  const [file, setFile] = useState<string | null>(null);
  async function submit() {
    if (busy || !user.trim()) return;
    const ok = await run({
      op: "configure",
      config: {
        zone,
        dorm_network: consent,
        ...(welcome ? { auto_guard: guard } : {}),
      },
      username: user.trim(),
      remember,
      ...(pass ? { password: pass } : {}),
    });
    if (ok) {
      setPass("");
      dirty(false);
      done();
    }
  }
  return (
    <form
      className="card stack settings-form"
      onSubmit={(e) => {
        e.preventDefault();
        void submit();
      }}
    >
      <h2>
        <ShieldCheck />
        {welcome
          ? t("设置校园网守护", "Set up campus access")
          : t("校园网账号", "Campus account")}
      </h2>
      <p>
        {t(
          "使用深圳大学校园网账号。未保存的密码仅在本次服务运行期间有效。",
          "Use your SZU network account. Unsaved passwords last only for this daemon session.",
        )}
      </p>
      {welcome && (
        <p>
          {t(
            "不确定区域时选自动。首次保存后建议先运行网络诊断。宿舍区需要单独授权。",
            "Choose Auto if unsure. Run Diagnostics after saving. Dorm sign-in needs separate approval.",
          )}
        </p>
      )}
      <div className="grid grid-cols-2 gap-3">
        <label>
          {t("账号", "Username")}
          <input
            autoComplete="off"
            maxLength={128}
            required
            value={user}
            onChange={(e) => setUser(e.target.value)}
          />
        </label>
        <label>
          {t("密码", "Password")}
          <input
            type="password"
            autoComplete="off"
            placeholder={
              s.has_secret && user.trim() === s.username
                ? t("留空保留密码", "Blank to keep")
                : ""
            }
            required={!s.has_secret || s.username !== user.trim()}
            value={pass}
            onChange={(e) => setPass(e.target.value)}
          />
        </label>
      </div>
      <label className="row">
        {t("网络区域", "Network zone")}
        <select value={zone} onChange={(e) => setZone(e.target.value)}>
          {Object.entries(zones).map(([id, [zh, en]]) => (
            <option key={id} value={id}>
              {t(zh, en)}
            </option>
          ))}
        </select>
      </label>
      <Toggle
        label={t(
          "将密码保存到系统凭据库",
          "Save password in OS credential store",
        )}
        value={remember}
        onChange={setRemember}
      />
      {welcome && (
        <Toggle
          label={t("自动守护校园网", "Auto guard")}
          value={guard}
          onChange={setGuard}
        />
      )}
      {zone !== "teaching" && (
        <div>
          <Toggle
            label={t(
              "允许当前网络的宿舍区认证",
              "Allow dorm sign-in on this network",
            )}
            value={approved}
            disabled={!s.network_id}
            onChange={(v) => (v ? setWarn(s.network_id) : setConsent(null))}
          />
          {consent && !approved && (
            <button type="button" onClick={() => setConsent(null)}>
              {t("撤销其他网络的授权", "Revoke previous network")}
            </button>
          )}
          <p>
            {t(
              "宿舍区认证使用未加密的 HTTP。仅在可信的宿舍网络中开启。",
              "Dorm sign-in uses unencrypted HTTP. Enable only on a trusted dorm network.",
            )}
          </p>
        </div>
      )}
      <div className="flex flex-wrap gap-2">
        <button className="primary" disabled={busy || !user.trim()}>
          {t("保存设置", "Save settings")}
        </button>
        <button
          type="button"
          disabled={busy}
          onClick={async () => {
            setPickFailed(false);
            try {
              setFile(
                await open({
                  multiple: false,
                  title: t("选择 .env 文件", "Choose .env file"),
                }),
              );
            } catch {
              setPickFailed(true);
            }
          }}
        >
          <FolderInput />
          {t("导入 .env", "Import .env")}
        </button>
        {welcome && (
          <button type="button" className="ghost" onClick={done}>
            {t("稍后设置", "Set up later")}
          </button>
        )}
      </div>
      {pickFailed && (
        <p role="alert">
          {t(
            "无法打开文件选择器，请重试。",
            "Could not open the file picker. Please retry.",
          )}
        </p>
      )}
      {changed && (
        <p className="pending">
          {t("账号设置尚未保存", "Unsaved account changes")}
        </p>
      )}
      <Confirm
        show={!!warn}
        cancel={() => setWarn(null)}
        confirm={() => {
          if (warn && warn === s.network_id) setConsent(warn);
          setWarn(null);
        }}
        t={t}
        title={
          warn === s.network_id
            ? t("确认信任当前网络？", "Trust this network?")
            : t("网络已变化", "Network changed")
        }
        description={
          warn !== s.network_id
            ? t(
                "本次授权已取消，请在确认网络后重新操作。",
                "Approval cancelled. Check the network and try again.",
              )
            : t(
                "同一网络中的攻击者可能截获认证信息。此授权仅适用于当前网络，保存设置后生效。",
                "Other people on this network could intercept credentials. This approval applies only to this network after saving.",
              )
        }
      />
      <Confirm
        show={!!file}
        cancel={() => setFile(null)}
        confirm={async () => {
          setFile(null);
          if (await run({ op: "import", path: file })) done();
        }}
        t={t}
        title={t("导入旧版设置？", "Import legacy settings?")}
        description={t(
          "导入将覆盖账号设置、保存密码到系统凭据库、暂停守护并撤销宿舍区授权。仅选择可信的本地文件。",
          "This replaces the account, stores the password in the OS vault, pauses monitoring and revokes dorm consent. Only import a trusted file.",
        )}
      />
    </form>
  );
}

export function Confirm({
  show,
  cancel,
  confirm,
  t,
  title,
  description,
}: {
  show: boolean;
  cancel: () => void;
  confirm: () => void;
  t: T;
  title: string;
  description: string;
}) {
  return (
    <Dialog.Root
      open={show}
      onOpenChange={(open) => {
        if (!open) cancel();
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="overlay" />
        <Dialog.Content className="modal card stack">
          <Dialog.Title>{title}</Dialog.Title>
          <Dialog.Description>{description}</Dialog.Description>
          <div className="flex gap-2 justify-end">
            <button onClick={cancel}>
              <X />
              {t("取消", "Cancel")}
            </button>
            <button className="primary" onClick={confirm}>
              {t("确认", "Confirm")}
            </button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

export function Timers({
  s,
  t,
  run,
  busy,
  dirty,
}: Pick<Props, "s" | "t" | "run" | "busy" | "dirty">) {
  const [values, setValues] = useState(
    [s.config.interval, s.config.timeout, s.config.auth_timeout].map(String),
  );
  const changed = values.some(
    (v, i) =>
      v !==
      String([s.config.interval, s.config.timeout, s.config.auth_timeout][i]),
  );
  useLayoutEffect(() => {
    dirty(changed);
    return () => dirty(false);
  }, [changed, dirty]);
  return (
    <form
      className="card stack settings-form"
      onSubmit={(e) => {
        e.preventDefault();
        const data = new FormData(e.currentTarget);
        void run({
          op: "configure",
          config: Object.fromEntries(
            Array.from(data, ([k, v]) => [k, Number(v)]),
          ),
        });
      }}
    >
      <h2>
        <Timer />
        {t("检测参数（秒）", "Timing (seconds)")}
      </h2>
      <p>
        {t(
          "教学区在线时，检测间隔最长 60 秒。异常后 5 秒复查，恢复后 15 秒内再次确认。",
          "Teaching checks run at most 60 seconds apart while online. Suspected outages are rechecked after 5 seconds and recovery within 15 seconds.",
        )}
      </p>
      <div className="grid grid-cols-3 gap-3">
        {(["interval", "timeout", "auth_timeout"] as const).map((key, i) => (
          <label key={key}>
            {
              [
                t("检测间隔", "Interval"),
                t("检测超时", "Probe timeout"),
                t("认证超时", "Auth timeout"),
              ][i]
            }
            <input
              type="number"
              name={key}
              min={i === 0 ? 5 : 1}
              max={[86400, 60, 120][i]}
              required
              value={values[i]}
              onChange={(e) =>
                setValues(values.map((v, j) => (i === j ? e.target.value : v)))
              }
            />
          </label>
        ))}
      </div>
      <div className="flex gap-2 items-center">
        <button className="w-fit" disabled={busy || !changed}>
          {t("应用参数", "Apply timing")}
        </button>
        <button
          type="button"
          disabled={busy}
          onClick={() => setValues(["60", "3", "10"])}
        >
          {t("填入默认值", "Use defaults")}
        </button>
        {changed && (
          <p className="pending">{t("参数尚未应用", "Unsaved timing")}</p>
        )}
      </div>
    </form>
  );
}
