import { spawn } from "node:child_process";
import fs from "node:fs";

export const killGroup = (pid: number) =>
  new Promise<void>((resolve) => {
    if (process.platform === "win32") {
      spawn("taskkill", ["/pid", String(pid), "/t", "/f"], { stdio: "ignore" })
        .on("error", () => resolve())
        .on("exit", () => resolve());
      return;
    }
    try {
      process.kill(-pid, "SIGKILL");
    } catch {}
    resolve();
  });

// Windows keeps a killed process's files locked for a moment. The maxRetries option of rmSync does
// not wait on every Node version this skill runs on, so this waits by itself.
export const removeDir = async (dir: string) => {
  for (let attempt = 1; ; attempt++)
    try {
      return fs.rmSync(dir, { recursive: true, force: true });
    } catch (error) {
      if (process.platform !== "win32" || attempt === 10) throw error;
      await new Promise((resolve) => setTimeout(resolve, attempt * 100));
    }
};
