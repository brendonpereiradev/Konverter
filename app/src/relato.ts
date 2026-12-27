// Janela "Relatar um problema": junta o registro em um arquivo para enviar.
import { botao, el } from "./elementos";
import * as nucleo from "./nucleo";
import type { Recente } from "./nucleo";

const tamanho = (bytes: number) =>
  bytes < 1e6 ? "menos de 1 MB" : `${(bytes / 1e6).toLocaleString("pt-BR", { maximumFractionDigits: bytes < 1e7 ? 1 : 0 })} MB`;

const janela = el("dialog", { class: "relato", "aria-labelledby": "relato-titulo" });

export async function relatar(caminho?: string) {
  if (janela.open) return;
  let livros: Recente[] = [];
  try {
    livros = await nucleo.recentes();
  } catch {
    // Sem a lista ainda dá para enviar o registro.
  }
  if (!janela.isConnected) document.body.append(janela);
  janela.replaceChildren(formulario(livros, caminho));
  janela.showModal();
}

function formulario(livros: Recente[], caminho?: string) {
  const livro = el(
    "select",
    { onchange: () => mostrarOriginal() },
    el("option", { value: "" }, "Nenhum em especial"),
    ...livros.map((l) =>
      el("option", { value: l.caminho, selected: l.caminho === caminho }, `${l.titulo} (${l.quando.slice(8, 10)}/${l.quando.slice(5, 7)}, ${l.quando.slice(11)})`),
    ),
  );
  const descricao = el("textarea", { rows: 4, placeholder: "Ex.: na página 57 o gráfico ficou cortado" });
  const levar = el("input", { type: "checkbox", checked: true });
  const rotulo = el("span");
  const original = el("label", { class: "marcar" }, levar, rotulo);
  const falhou = el("p", { class: "erro", role: "alert" });
  const salvar = el("button", { type: "submit", class: "principal" }, "Salvar relatório");

  const escolhido = () => livros.find((l) => l.caminho === livro.value);
  const mostrarOriginal = () => {
    const l = escolhido();
    levar.disabled = l?.tamanho == null;
    original.hidden = !l;
    rotulo.replaceChildren(
      ...(l?.tamanho == null
        ? ["O arquivo original não está mais no lugar; se puder, envie-o também."]
        : [`Incluir o arquivo original (${tamanho(l.tamanho)})`, el("small", {}, "Com ele dá para refazer a conversão e achar o erro.")]),
    );
  };
  mostrarOriginal();

  return el(
    "form",
    {
      onsubmit: async (e: Event) => {
        e.preventDefault();
        salvar.disabled = true;
        falhou.textContent = "";
        try {
          const l = escolhido();
          mostrarSalvo(await nucleo.relatar(l?.caminho ?? null, descricao.value, !!l && !levar.disabled && levar.checked));
        } catch (e) {
          falhou.textContent = nucleo.falha(e).mensagem;
          salvar.disabled = false;
        }
      },
    },
    el("h1", { id: "relato-titulo" }, "Relatar um problema"),
    el("p", { class: "dica" }, "O Konverter junta em um arquivo o que foi feito e os erros que apareceram. Nada é enviado sozinho."),
    el("label", { class: "campo" }, el("span", {}, "Livro com problema"), livro),
    el("label", { class: "campo" }, el("span", {}, "O que aconteceu"), descricao),
    original,
    falhou,
    el("div", { class: "botoes" }, salvar, botao("Cancelar", "discreto", () => janela.close())),
  );
}

function mostrarSalvo({ pasta, nome }: { pasta: string; nome: string }) {
  const fechar = botao("Fechar", "principal", () => janela.close());
  janela.replaceChildren(
    el(
      "div",
      { role: "status" },
      el("h1", { id: "relato-titulo" }, "Relatório salvo"),
      el("p", {}, "Abrimos a pasta com o arquivo ", el("strong", {}, nome), ". Envie esse arquivo para quem cuida do Konverter."),
      el("p", { class: "dica" }, `Ele fica guardado em ${pasta}.`),
      el("div", { class: "botoes" }, fechar),
    ),
  );
  fechar.focus();
}
