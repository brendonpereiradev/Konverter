import "@fontsource-variable/atkinson-hyperlegible-next";
import "./estilo.css";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open, save } from "@tauri-apps/plugin-dialog";
import { botao, el } from "./elementos";
import * as nucleo from "./nucleo";
import type { Andamento, Aviso, Feito, Tipo } from "./nucleo";
import { relatar } from "./relato";
import { aplicarTema } from "./tema";
import { iniciarRodape, rodape } from "./rodape";

type Estado = "lendo" | "novo" | "fila" | "convertendo" | "pronto" | "erro";

interface Livro {
  id: string;
  caminho: string;
  arquivo: string;
  pdf: boolean;
  titulo: string;
  autor: string;
  tipo: Tipo;
  paginas: number;
  temTexto: boolean;
  estado: Estado;
  andamento?: Andamento;
  erro?: string;
  semTexto?: boolean;
  feito?: Feito;
  /** Muda a cada conversão, para a prévia não vir do cache. */
  versao: number;
  /** Páginas trocadas pela imagem original: na tela e no livro já pronto. */
  inteiras: Set<number>;
  aplicadas: Set<number>;
  pagina: number;
  enviado?: { pasta: string; nome: string };
}

const TIPOS: Record<Tipo, [string, string]> = {
  livro: ["Texto", "Permite mudar o tamanho da letra, usar o dicionário e navegar pelo índice. O layout muda. Para livros e apostilas."],
  estudo: ["Imagem", "Mantém o layout do PDF. A letra não muda de tamanho. Para PDFs escaneados."],
  manga: ["Mangá", "Leitura da direita para a esquerda."],
  hq: ["HQ", "Leitura da esquerda para a direita."],
  webtoon: ["Webtoon", "Tira vertical, dividida entre os quadros."],
};

const APARELHOS: [string, string][] = [
  ["basic", "Kindle (11ª geração)"],
  ["paperwhite", "Paperwhite (até a 10ª geração)"],
  ["kpw5", "Paperwhite (11ª geração)"],
  ["kpw6", "Paperwhite (12ª geração)"],
  ["oasis", "Oasis"],
  ["colorsoft", "Colorsoft"],
  ["scribe", "Scribe"],
  ["scribe2025", "Scribe (2025)"],
  ["scribe-colorsoft", "Scribe Colorsoft"],
];

const EXTENSOES = ["pdf", "cbz", "zip", "cbr", "rar", "cb7", "7z", "cbt", "tar"];

const livros: Livro[] = [];
let escolhido: string | undefined;
let letra = Number(localStorage.getItem("letra")) || 14;
const ajuste = {
  aparelho: localStorage.getItem("aparelho") ?? "basic",
  loja: localStorage.getItem("loja") ?? "com.br",
  tema: localStorage.getItem("tema") ?? "sistema",
};

const maiuscula = (t: string) => t.charAt(0).toUpperCase() + t.slice(1);
const plural = (n: number, um: string, varios: string) => `${n} ${n === 1 ? um : varios}`;

// -------------------------------------------------------------------- ações

const atual = () => livros.find((l) => l.id === escolhido);

async function adicionar(caminhos: string[]) {
  const novos: Livro[] = [];
  for (const caminho of caminhos) {
    const arquivo = caminho.split(/[\\/]/).pop() ?? caminho;
    const livro: Livro = {
      id: crypto.randomUUID().slice(0, 8),
      caminho,
      arquivo,
      pdf: /\.pdf$/i.test(arquivo),
      titulo: arquivo,
      autor: "",
      tipo: "livro",
      paginas: 0,
      temTexto: false,
      estado: "lendo",
      versao: 0,
      inteiras: new Set(),
      aplicadas: new Set(),
      pagina: 1,
    };
    livros.push(livro);
    novos.push(livro);
  }
  if (!novos.length) return;
  escolhido = novos[0].id;
  desenhar();
  for (const livro of novos) {
    try {
      Object.assign(livro, await nucleo.olhar(livro.caminho), { estado: "novo" });
    } catch (e) {
      Object.assign(livro, { estado: "erro", erro: nucleo.falha(e).mensagem });
    }
    if (livros.includes(livro)) mudou(livro);
  }
}

/** Janela de escolha aberta: a atualização espera. */
let escolhendo = false;

async function escolher<T>(pergunta: Promise<T>) {
  escolhendo = true;
  try {
    return await pergunta;
  } finally {
    escolhendo = false;
  }
}

async function escolherArquivos() {
  const r = await escolher(open({ multiple: true, filters: [{ name: "Arquivos", extensions: EXTENSOES }] }));
  if (r) await adicionar(r);
}

async function escolherPasta() {
  const r = await escolher(open({ directory: true }));
  if (r) await adicionar([r]);
}

function pedirConversao(livro: Livro) {
  livro.estado = "fila";
  livro.erro = undefined;
  livro.semTexto = false;
  mudou(livro);
  void andarFila();
}

let convertendo = false;

/** Um de cada vez: a conversão já usa todos os núcleos do processador. */
async function andarFila() {
  if (convertendo) return;
  convertendo = true;
  for (let livro; (livro = livros.find((l) => l.estado === "fila")); ) {
    await converter(livro);
  }
  convertendo = false;
}

async function converter(livro: Livro) {
  livro.estado = "convertendo";
  livro.andamento = { etapa: "Abrindo", feito: 0, total: 0 };
  mudou(livro);
  const inteiras = new Set(livro.inteiras);
  try {
    livro.feito = await nucleo.converter(
      livro.id,
      {
        caminho: livro.caminho,
        tipo: livro.tipo,
        titulo: livro.titulo,
        autor: livro.autor,
        aparelho: ajuste.aparelho,
        inteiras: livro.tipo === "livro" ? [...inteiras] : [],
      },
      (a) => {
        livro.andamento = a;
        mostrarAndamento(livro);
      },
    );
    const primeira = !livro.versao;
    livro.versao += 1;
    livro.aplicadas = inteiras;
    livro.enviado = undefined;
    livro.paginas = livro.feito.paginas;
    livro.estado = "pronto";
    if (primeira) livro.pagina = livro.feito.avisos.find((a) => !a.inteira)?.pagina ?? 1;
  } catch (e) {
    const f = nucleo.falha(e);
    livro.estado = f.cancelada ? (livro.versao ? "pronto" : "novo") : "erro";
    livro.erro = f.semTexto ? "PDF sem texto utilizável. Use o formato Imagem." : f.mensagem;
    livro.semTexto = f.semTexto;
  }
  if (livros.includes(livro)) mudou(livro);
}

function cancelar(livro: Livro) {
  if (livro.estado === "fila") {
    livro.estado = livro.versao ? "pronto" : "novo";
    mudou(livro);
  } else void nucleo.cancelar(livro.id);
}

function remover(livro: Livro) {
  const i = livros.indexOf(livro);
  livros.splice(i, 1);
  nucleo.anotar("tirou", { id: livro.id, caminho: livro.caminho });
  void nucleo.remover(livro.id);
  if (escolhido === livro.id) escolhido = livros[Math.min(i, livros.length - 1)]?.id;
  desenhar();
}

async function enviar(livro: Livro) {
  try {
    livro.enviado = await nucleo.enviar(livro.id, livro.titulo, ajuste.loja);
    livro.erro = undefined;
  } catch (e) {
    livro.erro = nucleo.falha(e).mensagem;
    nucleo.anotar("falhou", { id: livro.id, mensagem: livro.erro });
  }
  if (atual() === livro) desenharRecado(livro);
}

async function salvar(livro: Livro) {
  const destino = await save({
    defaultPath: `${livro.titulo.replace(/[<>:"/\\|?*]+/g, " ").trim() || "Livro"}.mobi`,
    filters: [{ name: "Kindle", extensions: ["mobi"] }, { name: "EPUB", extensions: ["epub"] }],
  });
  if (!destino) return;
  try {
    await nucleo.salvar(livro.id, destino);
    livro.erro = undefined;
  } catch (e) {
    livro.erro = nucleo.falha(e).mensagem;
    nucleo.anotar("falhou", { id: livro.id, mensagem: livro.erro });
  }
  if (atual() === livro) desenharRecado(livro);
}

// ------------------------------------------------------------------ desenho

const raiz = document.querySelector<HTMLDivElement>("#app")!;
const lista = el("ul", { class: "lista" });
const todos = el("div", { class: "todos" });
const painel = el("main", { class: "painel" });

function seletor(nome: keyof typeof ajuste, rotulo: string, opcoes: [string, string][]) {
  const s = el(
    "select",
    {
      onchange: () => {
        ajuste[nome] = s.value;
        localStorage.setItem(nome, s.value);
        if (nome === "tema") void aplicarTema(s.value);
      },
    },
    ...opcoes.map(([v, t]) => el("option", { value: v, selected: v === ajuste[nome] }, t)),
  );
  return el("label", { class: "campo" }, el("span", {}, rotulo), s);
}

const lateral = el(
  "aside",
  { class: "lateral" },
  el(
    "div",
    { class: "entrada" },
    botao("Arquivos", "secundario", escolherArquivos, { title: "Adicionar arquivos" }),
    botao("Pasta", "secundario", escolherPasta, { title: "Adicionar pasta de imagens" }),
  ),
  el("div", { class: "fila" }, todos, lista),
  el(
    "div",
    { class: "ajustes" },
    seletor("aparelho", "Kindle", APARELHOS),
    seletor("loja", "Amazon", [["com.br", "Brasil"], ["com", "EUA"]]),
    seletor("tema", "Tema", [["sistema", "Sistema"], ["claro", "Claro"], ["escuro", "Escuro"], ["verde", "Verde"]]),
  ),
  el("div", { class: "pe" }),
);

function vazio() {
  return el(
    "main",
    { class: "vazio" },
    el("div", { class: "aparelho parado", "aria-hidden": "true" }, el("div", { class: "visor" }, el("i"), el("i"), el("i", { class: "marcado" }), el("i"), el("i"))),
    el(
      "div",
      {},
      el("h1", {}, "Arraste os arquivos para cá"),
      el("p", {}, "PDF, CBZ, CBR, CB7, ZIP ou pasta de imagens."),
      el(
        "div",
        { class: "botoes" },
        botao("Arquivos", "principal", escolherArquivos),
        botao("Pasta", "secundario", escolherPasta),
      ),
    ),
    rodape,
  );
}

function situacao(l: Livro): string {
  switch (l.estado) {
    case "lendo":
      return "Lendo";
    case "novo":
      return l.paginas ? plural(l.paginas, "página", "páginas") : "Novo";
    case "fila":
      return "Fila";
    case "convertendo":
      return porcentagem(l);
    case "erro":
      return "Erro";
    case "pronto": {
      if (l.enviado) return "Exportado";
      const n = duvidas(l).length;
      return n ? `Revisar (${n})` : "Pronto";
    }
  }
}

function porcentagem(l: Livro) {
  const a = l.andamento;
  return a?.total ? `Convertendo ${Math.round((a.feito / a.total) * 100)}%` : (a?.etapa ?? "Convertendo");
}

const duvidas = (l: Livro): Aviso[] => (l.feito?.avisos ?? []).filter((a) => !l.aplicadas.has(a.pagina));

function desenharLista() {
  const novos = livros.filter((l) => l.estado === "novo");
  todos.replaceChildren(
    ...(novos.length > 1
      ? [botao(`Converter (${novos.length})`, "secundario", () => novos.forEach(pedirConversao), { title: "Converter todos os arquivos novos" })]
      : []),
  );
  lista.replaceChildren(
    ...livros.map((l) =>
      el(
        "li",
        { class: l.id === escolhido ? "escolhido" : "" },
        el(
          "button",
          {
            type: "button",
            class: "item",
            "aria-current": l.id === escolhido ? "true" : undefined,
            onclick: () => {
              escolhido = l.id;
              desenhar();
            },
          },
          el("strong", {}, l.titulo || l.arquivo),
          el("span", { class: `situacao ${l.estado}`, "data-id": l.id }, situacao(l)),
        ),
        botao("×", "tirar", () => remover(l), { "aria-label": `Remover ${l.titulo}`, title: "Remover" }),
      ),
    ),
  );
}

function mostrarAndamento(l: Livro) {
  const s = lista.querySelector(`[data-id="${l.id}"]`);
  if (s) s.textContent = situacao(l);
  if (atual() !== l) return;
  const a = l.andamento!;
  const barra = painel.querySelector<HTMLProgressElement>("progress");
  const texto = painel.querySelector(".etapa");
  if (barra && a.total) {
    barra.max = a.total;
    barra.value = a.feito;
  } else barra?.removeAttribute("value");
  if (texto) texto.textContent = a.total ? `${a.etapa} ${a.feito} de ${a.total}` : a.etapa;
}

function campo(l: Livro, nome: "titulo" | "autor", rotulo: string, dica = "") {
  const i = el("input", {
    type: "text",
    value: l[nome],
    placeholder: dica,
    oninput: () => {
      l[nome] = i.value;
      if (nome === "titulo") desenharLista();
    },
  });
  return el("label", { class: "campo" }, el("span", {}, rotulo), i);
}

const avisoDeErro = (l: Livro) =>
  el(
    "div",
    { class: "falha" },
    el("p", { class: "erro", role: "alert" }, l.erro ?? ""),
    botao("Suporte", "discreto", () => void relatar(l.caminho)),
  );

function formulario(l: Livro) {
  const tipos: Tipo[] = l.pdf ? ["livro", "estudo", "manga", "hq", "webtoon"] : ["manga", "hq", "webtoon"];
  const dica =
    l.pdf && l.paginas && !l.temTexto
      ? "PDF sem texto utilizável, provavelmente escaneado. Use o formato Imagem."
      : "";
  return el(
    "form",
    {
      class: "formulario",
      onsubmit: (e: Event) => {
        e.preventDefault();
        pedirConversao(l);
      },
    },
    el("h1", {}, l.arquivo),
    l.estado === "erro" && avisoDeErro(l),
    l.semTexto &&
      botao("Converter como Imagem", "secundario", () => {
        l.tipo = "estudo";
        pedirConversao(l);
      }),
    el("div", { class: "dois" }, campo(l, "titulo", "Título"), campo(l, "autor", "Autor", "Opcional")),
    el(
      "fieldset",
      {},
      el("legend", {}, "Formato"),
      dica && el("p", { class: "dica" }, dica),
      ...tipos.map((t) =>
        el(
          "label",
          { class: "tipo" },
          el("input", { type: "radio", name: "tipo", value: t, checked: t === l.tipo, disabled: t === "livro" && !l.temTexto, onchange: () => (l.tipo = t) }),
          el("span", {}, el("strong", {}, TIPOS[t][0]), el("span", {}, TIPOS[t][1])),
        ),
      ),
    ),
    el("div", { class: "botoes" }, el("button", { type: "submit", class: "principal" }, "Converter")),
  );
}

function espera(l: Livro) {
  const parado = l.estado !== "convertendo";
  return el(
    "div",
    { class: "espera" },
    el("h1", {}, l.titulo || l.arquivo),
    !parado && el("progress", { "aria-label": "Andamento da conversão" }),
    el("p", { class: "etapa", "aria-live": "off" }, l.estado === "lendo" ? "Lendo" : parado ? "Fila" : "Abrindo"),
    l.estado !== "lendo" && el("div", { class: "botoes" }, botao("Cancelar", "secundario", () => cancelar(l))),
  );
}

const endereco = (l: Livro, resto: string) => `http://livro.localhost/${l.id}/${l.versao}/${resto}`;

function recado(l: Livro): Node {
  if (l.erro) return avisoDeErro(l);
  if (l.enviado)
    return el(
      "p",
      { class: "aviso", role: "status" },
      "Arraste ",
      el("strong", {}, l.enviado.nome),
      " para a página da Amazon e confirme o envio. Pasta: ",
      l.enviado.pasta,
    );
  return document.createDocumentFragment();
}

function desenharRecado(l: Livro) {
  painel.querySelector(".recado")?.replaceChildren(recado(l));
  desenharLista();
}

function revisao(l: Livro) {
  const f = l.feito!;
  const troca = l.pdf && l.tipo === "livro";
  const pendente = () => l.inteiras.symmetricDifference(l.aplicadas).size > 0;

  const folha = el("img", { alt: "" });
  const visor = el("iframe", { title: "Como fica no Kindle" });
  const numero = el("input", { type: "number", min: 1, max: f.paginas, "aria-label": "Página do PDF" });
  const formato = (comoImagem: boolean) => {
    if (l.inteiras.has(l.pagina) === comoImagem) return;
    if (comoImagem) l.inteiras.add(l.pagina);
    else l.inteiras.delete(l.pagina);
    nucleo.anotar("trocou", { id: l.id, pagina: l.pagina, inteira: l.inteiras.has(l.pagina) });
    atualizar();
  };
  const emTexto = botao("Texto", "", () => formato(false));
  const emImagem = botao("Imagem", "", () => formato(true));
  const trocar = el("span", { class: "par", role: "group", "aria-label": "Formato da página", title: "Formato desta página" }, emTexto, emImagem);
  const acoes = el("div", { class: "botoes" });
  const notas = el("ol", { class: "notas" });

  const mostrar = () => {
    // Direto no trecho em amarelo, se a página tiver um.
    const trecho = l.tipo === "livro" && duvidas(l).some((a) => a.pagina === l.pagina && !a.inteira);
    visor.src = endereco(l, `livro.html?letra=${letra}#${trecho ? "d" : "pg"}${l.pagina}`);
  };
  const atualizar = () => {
    numero.value = String(l.pagina);
    const inteira = l.inteiras.has(l.pagina);
    emTexto.setAttribute("aria-pressed", String(!inteira));
    emImagem.setAttribute("aria-pressed", String(inteira));
    acoes.replaceChildren(
      ...(pendente()
        ? [
            botao(`Refazer (${l.inteiras.symmetricDifference(l.aplicadas).size})`, "principal", () => pedirConversao(l)),
            botao("Desfazer", "discreto", () => {
              l.inteiras = new Set(l.aplicadas);
              atualizar();
            }),
          ]
        : [
            botao("Enviar", "principal", () => enviar(l), { title: "Enviar pelo Send to Kindle" }),
            botao("Salvar", "secundario", () => salvar(l), { title: "Salvar o arquivo para copiar por cabo" }),
          ]),
    );
    const linhas = [
      ...duvidas(l),
      ...[...new Set([...l.inteiras, ...l.aplicadas])].map((pagina) => ({
        pagina,
        motivo: !l.inteiras.has(pagina) ? "Texto (pendente)" : l.aplicadas.has(pagina) ? "Imagem" : "Imagem (pendente)",
        inteira: false,
      })),
    ].sort((a, b) => a.pagina - b.pagina);
    const unicas = linhas.filter((a, i) => linhas.findLastIndex((b) => b.pagina === a.pagina) === i);
    notas.replaceChildren(
      ...unicas.map((a) =>
        el(
          "li",
          {},
          el(
            "button",
            { type: "button", "aria-current": a.pagina === l.pagina ? "true" : undefined, onclick: () => {
              nucleo.anotar("olhou", { id: l.id, pagina: a.pagina, motivo: a.motivo });
              ir(a.pagina);
            } },
            el("mark", {}, String(a.pagina)),
            el("span", {}, maiuscula(a.inteira ? `Imagem: ${a.motivo}` : a.motivo)),
          ),
        ),
      ),
    );
  };
  const ir = (n: number) => {
    l.pagina = Math.max(1, Math.min(f.paginas, Math.round(n) || 1));
    if (l.pdf) folha.src = endereco(l, `original/${l.pagina}.png`);
    folha.alt = `Página ${l.pagina} do PDF`;
    mostrar();
    atualizar();
  };
  numero.addEventListener("change", () => ir(numero.valueAsNumber));
  const mudarLetra = (quanto: number) => {
    letra = Math.max(10, Math.min(32, letra + quanto));
    localStorage.setItem("letra", String(letra));
    mostrar();
  };
  irPara = (passo) => ir(l.pagina + passo);
  queueMicrotask(() => ir(l.pagina));

  const resumo =
    l.tipo === "livro"
      ? `${plural(f.paginas, "página", "páginas")}, ${plural(f.imagens, "imagem", "imagens")}`
      : f.telas
        ? `${plural(f.paginas, "página", "páginas")}, ${plural(f.telas, "tela", "telas")}`
        : plural(f.paginas, "página", "páginas");

  return el(
    "div",
    { class: `revisao${l.pdf ? "" : " so-visor"}` },
    el("header", {}, el("div", {}, el("h1", {}, l.titulo || l.arquivo), el("p", {}, resumo)), acoes),
    el("div", { class: "recado" }, recado(l)),
    el(
      "div",
      { class: "mesa" },
      l.pdf &&
        el(
          "figure",
          { class: "folha" },
          el("div", { class: "papel" }, folha),
          el(
            "figcaption",
            {},
            botao("‹", "passo", () => ir(l.pagina - 1), { "aria-label": "Página anterior" }),
            el("label", {}, "Página ", numero, ` de ${f.paginas}`),
            botao("›", "passo", () => ir(l.pagina + 1), { "aria-label": "Próxima página" }),
          ),
        ),
      el(
        "figure",
        { class: "kindle" },
        el("div", { class: "aparelho" }, visor),
        el(
          "figcaption",
          {},
          l.tipo === "livro"
            ? el(
                "span",
                {},
                botao("A", "passo menor", () => mudarLetra(-2), { "aria-label": "Diminuir a letra" }),
                botao("A", "passo maior", () => mudarLetra(2), { "aria-label": "Aumentar a letra" }),
              )
            : "Prévia",
          troca && trocar,
        ),
      ),
      l.pdf &&
        el(
          "section",
          { class: "conferir" },
          el("h2", {}, "Revisão"),
          el(
            "p",
            {},
            duvidas(l).length
              ? troca && duvidas(l).some((a) => !a.inteira)
                ? "Compare o trecho em amarelo com o PDF. Se houver erro, mude a página para Imagem."
                : "Páginas completas, com layout diferente das demais."
              : "Nenhum erro encontrado.",
          ),
          notas,
        ),
    ),
  );
}

let irPara: ((passo: number) => void) | undefined;

function desenharPainel() {
  irPara = undefined;
  const l = atual();
  if (!l) return;
  const conteudo =
    l.estado === "pronto" ? revisao(l) : l.estado === "novo" || l.estado === "erro" ? formulario(l) : espera(l);
  painel.replaceChildren(conteudo);
}

function mudou(l: Livro) {
  desenharLista();
  if (atual() === l) desenharPainel();
}

function desenhar() {
  if (!livros.length) {
    raiz.replaceChildren(vazio());
    return;
  }
  if (!lateral.isConnected) {
    lateral.querySelector(".pe")!.replaceChildren(rodape);
    raiz.replaceChildren(lateral, painel);
  }
  desenharLista();
  desenharPainel();
}

window.addEventListener("keydown", (e) => {
  if (e.target instanceof HTMLInputElement || e.target instanceof HTMLSelectElement) return;
  if (e.key === "ArrowLeft") irPara?.(-1);
  if (e.key === "ArrowRight") irPara?.(1);
});

void getCurrentWebview().onDragDropEvent(({ payload }) => {
  raiz.classList.toggle("recebendo", payload.type === "enter" || payload.type === "over");
  if (payload.type === "drop") void adicionar(payload.paths);
});

// Defeitos da própria tela também entram no relatório.
window.addEventListener("error", (e) =>
  nucleo.anotar("defeito", { mensagem: e.message, onde: `${e.filename}:${e.lineno}:${e.colno}`, pilha: String(e.error?.stack ?? "") }),
);
window.addEventListener("unhandledrejection", (e) =>
  nucleo.anotar("defeito", { mensagem: nucleo.falha(e.reason).mensagem, pilha: String(e.reason?.stack ?? "") }),
);

void aplicarTema(ajuste.tema);
desenhar();
void iniciarRodape(
  () => void relatar(atual()?.caminho),
  () => !livros.length && !escolhendo && !document.querySelector("dialog[open]"),
);
