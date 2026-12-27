import "@fontsource-variable/atkinson-hyperlegible-next";
import "./estilo.css";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open, save } from "@tauri-apps/plugin-dialog";
import { botao, el } from "./elementos";
import * as nucleo from "./nucleo";
import type { Andamento, Aviso, Feito, Tipo } from "./nucleo";
import { relatar } from "./relato";
import { avisarRodape, iniciarRodape, rodape } from "./rodape";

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
  livro: ["Livro com letra ajustável", "O texto vira texto de verdade, com dicionário e índice. Diagramas e tabelas vão como imagem."],
  estudo: ["Páginas como no PDF", "Para PDF escaneado, ou quando o visual importa mais que mudar o tamanho da letra."],
  manga: ["Mangá", "Lê da direita para a esquerda."],
  hq: ["HQ", "Lê da esquerda para a direita."],
  webtoon: ["Webtoon", "Tira vertical, cortada entre os quadros."],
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
};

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

async function escolherArquivos() {
  const r = await open({ multiple: true, filters: [{ name: "Livros e quadrinhos", extensions: EXTENSOES }] });
  if (r) await adicionar(r);
}

async function escolherPasta() {
  const r = await open({ directory: true });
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
  livro.andamento = { etapa: "Abrindo o arquivo", feito: 0, total: 0 };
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
    livro.erro = f.mensagem;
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
    filters: [{ name: "Kindle, por cabo", extensions: ["mobi"] }, { name: "EPUB", extensions: ["epub"] }],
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

function seletor(nome: "aparelho" | "loja", rotulo: string, opcoes: [string, string][]) {
  const s = el(
    "select",
    {
      onchange: () => {
        ajuste[nome] = s.value;
        localStorage.setItem(nome, s.value);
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
    botao("Adicionar arquivos", "secundario", escolherArquivos),
    botao("Adicionar pasta", "discreto", escolherPasta),
  ),
  el("div", { class: "fila" }, todos, lista),
  el(
    "div",
    { class: "ajustes" },
    seletor("aparelho", "Kindle", APARELHOS),
    seletor("loja", "Conta da Amazon", [["com.br", "amazon.com.br"], ["com", "amazon.com"]]),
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
      el("h1", {}, "Solte aqui o que você quer ler no Kindle"),
      el("p", {}, "Apostilas e livros em PDF, mangás, HQs e webtoons. Também servem CBZ, CBR, CB7, ZIP e pastas de imagens."),
      el(
        "div",
        { class: "botoes" },
        botao("Escolher arquivos", "principal", escolherArquivos),
        botao("Escolher pasta de imagens", "discreto", escolherPasta),
      ),
    ),
    rodape,
  );
}

function situacao(l: Livro): string {
  switch (l.estado) {
    case "lendo":
      return "Lendo o arquivo";
    case "novo":
      return l.paginas ? plural(l.paginas, "página", "páginas") : "Pronto para converter";
    case "fila":
      return "Na fila";
    case "convertendo":
      return porcentagem(l);
    case "erro":
      return "Não converteu";
    case "pronto": {
      if (l.enviado) return "Separado para envio";
      const n = duvidas(l).length;
      return n ? `Vale olhar ${plural(n, "página", "páginas")}` : "Pronto para enviar";
    }
  }
}

function porcentagem(l: Livro) {
  const a = l.andamento;
  return a?.total ? `Convertendo, ${Math.round((a.feito / a.total) * 100)}%` : (a?.etapa ?? "Convertendo");
}

const duvidas = (l: Livro): Aviso[] => (l.feito?.avisos ?? []).filter((a) => !l.aplicadas.has(a.pagina));

function desenharLista() {
  avisarRodape({ convertendo: livros.some((l) => l.estado === "convertendo" || l.estado === "fila"), comLivros: livros.length > 0 });
  const novos = livros.filter((l) => l.estado === "novo");
  todos.replaceChildren(
    ...(novos.length > 1
      ? [botao(`Converter os ${novos.length} livros`, "secundario", () => novos.forEach(pedirConversao))]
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
        botao("×", "tirar", () => remover(l), { "aria-label": `Tirar ${l.titulo} da lista`, title: "Tirar da lista" }),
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
  if (texto) texto.textContent = a.total ? `${a.etapa}: ${a.feito} de ${a.total}` : a.etapa;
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
    botao("Relatar este problema", "discreto", () => void relatar(l.caminho)),
  );

function formulario(l: Livro) {
  const tipos: Tipo[] = l.pdf ? ["livro", "estudo", "manga", "hq", "webtoon"] : ["manga", "hq", "webtoon"];
  const dica =
    l.pdf && !l.temTexto
      ? "Este PDF não tem texto que dê para usar; parece escaneado. Por isso sugerimos manter as páginas como no PDF."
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
      botao("Converter mantendo as páginas do PDF", "secundario", () => {
        l.tipo = "estudo";
        pedirConversao(l);
      }),
    el("div", { class: "dois" }, campo(l, "titulo", "Título"), campo(l, "autor", "Autor", "Opcional")),
    el(
      "fieldset",
      {},
      el("legend", {}, "Como converter"),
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
    el("p", { class: "etapa", "aria-live": "off" }, l.estado === "lendo" ? "Lendo o arquivo" : parado ? "Na fila: começa quando o livro anterior terminar." : "Abrindo o arquivo"),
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
      "Abrimos a página da Amazon e a pasta com o arquivo ",
      el("strong", {}, l.enviado.nome),
      ". Arraste o arquivo para a página e confirme o envio. Ele fica guardado em ",
      l.enviado.pasta,
      ".",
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
  const trocar = botao("", "secundario", () => {
    if (!l.inteiras.delete(l.pagina)) l.inteiras.add(l.pagina);
    nucleo.anotar("trocou", { id: l.id, pagina: l.pagina, inteira: l.inteiras.has(l.pagina) });
    atualizar();
  });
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
    trocar.textContent = inteira ? "Voltar ao texto" : "Usar página como imagem";
    acoes.replaceChildren(
      ...(pendente()
        ? [
            botao(`Refazer com ${plural(l.inteiras.symmetricDifference(l.aplicadas).size, "troca", "trocas")}`, "principal", () => pedirConversao(l)),
            botao("Desfazer trocas", "discreto", () => {
              l.inteiras = new Set(l.aplicadas);
              atualizar();
            }),
          ]
        : [
            botao("Enviar para o Kindle", "principal", () => enviar(l)),
            botao("Salvar para copiar por cabo", "discreto", () => salvar(l)),
          ]),
    );
    const linhas = [
      ...duvidas(l),
      ...[...new Set([...l.inteiras, ...l.aplicadas])].map((pagina) => ({
        pagina,
        motivo: !l.inteiras.has(pagina) ? "volta a ser texto" : l.aplicadas.has(pagina) ? "trocada pela imagem" : "será trocada pela imagem",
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
            el("span", {}, a.inteira ? `foi inteira, como imagem: ${a.motivo}` : a.motivo),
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
      ? `${plural(f.paginas, "página", "páginas")}, com ${plural(f.imagens, "imagem", "imagens")}. As letras e as imagens foram conferidas no arquivo pronto.`
      : f.telas
        ? `${plural(f.paginas, "página", "páginas")} em ${plural(f.telas, "tela", "telas")}. Todo o conteúdo foi conferido no arquivo pronto.`
        : `${plural(f.paginas, "página", "páginas")}.`;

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
            : "Role para ver as telas",
          troca && trocar,
        ),
      ),
      l.pdf &&
        el(
          "section",
          { class: "conferir" },
          el("h2", {}, duvidas(l).length ? "Vale olhar" : "Nada a corrigir"),
          el(
            "p",
            {},
            duvidas(l).length
              ? troca
                ? "O trecho está em amarelo. Compare com o PDF e, se ficou estranho, use a página como imagem."
                : "Estas páginas estão completas, mas saíram de um jeito diferente das outras."
              : "Nenhuma página chamou atenção. Se quiser, folheie o livro antes de enviar.",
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
    avisarRodape({ convertendo: false, comLivros: false });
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

desenhar();
void iniciarRodape(() => void relatar(atual()?.caminho));
