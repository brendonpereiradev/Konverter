// Criação de elementos da página.

export type Filho = Node | string | false | null | undefined;

export function el<K extends keyof HTMLElementTagNameMap>(
  nome: K,
  atributos: Record<string, unknown> = {},
  ...filhos: Filho[]
): HTMLElementTagNameMap[K] {
  const e = document.createElement(nome);
  for (const [k, v] of Object.entries(atributos)) {
    if (k.startsWith("on")) e.addEventListener(k.slice(2), v as EventListener);
    else if (typeof v === "boolean") e.toggleAttribute(k, v);
    else if (v !== undefined) e.setAttribute(k, String(v));
  }
  e.append(...filhos.filter((f): f is Node | string => f !== false && f !== null && f !== undefined));
  return e;
}

export const botao = (texto: string, classe: string, aoClicar: () => void, mais: Record<string, unknown> = {}) =>
  el("button", { type: "button", class: classe, onclick: aoClicar, ...mais }, texto);
