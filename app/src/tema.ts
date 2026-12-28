// Tema da página e da barra da janela, que só conhece claro e escuro.
import { getCurrentWindow } from "@tauri-apps/api/window";

export async function aplicarTema(tema: string) {
  const fixo = tema === "claro" || tema === "verde" ? "light" : tema === "escuro" ? "dark" : null;
  document.documentElement.dataset.tema = tema;
  document.documentElement.style.colorScheme = fixo ?? "light dark";
  // Com `null`, a janela volta a seguir o Windows.
  await getCurrentWindow().setTheme(fixo).catch(() => {});
}
