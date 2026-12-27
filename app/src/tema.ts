// Tema claro ou escuro, na página e na barra da janela.
import { getCurrentWindow } from "@tauri-apps/api/window";

export async function aplicarTema(tema: string) {
  const fixo = tema === "claro" ? "light" : tema === "escuro" ? "dark" : null;
  document.documentElement.style.colorScheme = fixo ?? "light dark";
  // Com `null`, a janela volta a seguir o Windows.
  await getCurrentWindow().setTheme(fixo).catch(() => {});
}
