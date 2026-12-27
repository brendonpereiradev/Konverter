// Rodapé comum às duas telas: versão, atualização e relatório de problemas.
import { getVersion } from "@tauri-apps/api/app";
import { botao, el } from "./elementos";
import * as nucleo from "./nucleo";

const HORAS = 60 * 60 * 1000;

const novidade = el("div", { class: "novidade", role: "status" });
const versao = botao("", "versao", () => void procurar(), { title: "Procurar atualização" });
let relatarAtual = () => {};
export const rodape = el(
  "footer",
  { class: "rodape" },
  novidade,
  botao("Suporte", "discreto", () => relatarAtual()),
  versao,
);

let numero = "";
let pronta: string | null = null;
let procurando = false;
let livre = () => false;

const situacao = (texto = "") => (versao.textContent = `Versão ${numero}${texto && ` (${texto})`}`);

async function procurar() {
  if (procurando) return;
  procurando = true;
  situacao("verificando");
  try {
    pronta = await nucleo.procurarAtualizacao();
    situacao();
  } catch {
    situacao("falha ao verificar");
  }
  if (pronta && livre()) await instalar();
  procurando = false;
  novidade.replaceChildren(...(pronta ? [el("p", {}, `Versão ${pronta}: instala ao fechar.`)] : []));
}

/** O app fecha e reabre sozinho; só acontece sem nenhum livro na lista. */
async function instalar() {
  document.body.classList.add("atualizando");
  await new Promise((r) => setTimeout(r, 800));
  try {
    // Um arquivo pode ter sido solto na janela enquanto isso.
    if (livre() && (await nucleo.atualizar())) return;
  } catch {
    // O motivo já está no registro; resta a instalação ao fechar.
  }
  document.body.classList.remove("atualizando");
}

export async function iniciarRodape(relatar: () => void, semTrabalho: () => boolean) {
  relatarAtual = relatar;
  livre = semTrabalho;
  numero = await getVersion();
  await procurar();
  setInterval(procurar, 6 * HORAS);
}
