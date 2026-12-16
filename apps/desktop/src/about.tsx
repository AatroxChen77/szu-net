import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ShieldCheck, RefreshCw, Keyboard } from "lucide-react";
import type { T } from "./model";

export function About({
  t,
  version,
  daemon,
}: {
  t: T;
  version: string;
  daemon?: string;
}) {
  const [check, setCheck] = useState<"idle" | "checking" | "failed" | "done">(
    "idle",
  );
  const [latest, setLatest] = useState<string | null>(null);
  async function updates() {
    setCheck("checking");
    try {
      setLatest(await invoke<string | null>("check_updates"));
      setCheck("done");
    } catch {
      setCheck("failed");
    }
  }
  return (
    <>
      <article className="card stack">
        <h2>
          <ShieldCheck />
          SZU Network Guardian
        </h2>
        <p>
          {t(
            "深圳大学校园网连接检测与自动认证。配置和活动记录保存在本机。",
            "SZU connectivity checks and sign-in. Settings and activity stay on this device.",
          )}
        </p>
        <div className="row">
          {t("桌面端", "Desktop")}
          <code>{version}</code>
        </div>
        <div className="row">
          {t("后台服务", "Daemon")}
          <code>{daemon ?? "—"}</code>
        </div>
        {daemon && daemon !== version && (
          <p role="alert">
            {t(
              "版本不一致，请从托盘退出全部程序，再从同一目录启动新版。",
              "Version mismatch. Quit both processes and restart from the same folder.",
            )}
          </p>
        )}
        <p>
          {t(
            "点击后查询 GitHub 公开发行版，含预览版。不上传账号或日志，不自动安装。",
            "Check public GitHub releases including previews. No account or logs are sent. Installation is manual.",
          )}
        </p>
        <button
          className="w-fit"
          disabled={check === "checking"}
          onClick={updates}
        >
          <RefreshCw />
          {check === "checking"
            ? t("正在检查…", "Checking…")
            : t("检查更新", "Check for updates")}
        </button>
        {check === "failed" && (
          <p role="alert">
            {t(
              "无法获取版本列表，请检查 GitHub 连接后重试。",
              "Could not reach GitHub releases. Check your connection and retry.",
            )}
          </p>
        )}
        {check === "done" && (
          <p role="status">
            {latest
              ? t("发现新版 ", "New release ") + latest
              : t("未发现更新的公开版本。", "No newer public release found.")}
          </p>
        )}
        <code className="select-text text-xs">
          https://github.com/AatroxChen77/szu-net/releases
        </code>
      </article>
      <article className="card stack">
        <h2>
          <Keyboard />
          {t("快捷键", "Shortcuts")}
        </h2>
        <div className="row">
          {t("切换左侧页面", "Switch sections")}
          <kbd>Ctrl + 1 – 6</kbd>
        </div>
        <div className="row">
          {t("打开设置", "Open settings")}
          <kbd>Ctrl + ,</kbd>
        </div>
      </article>
    </>
  );
}
