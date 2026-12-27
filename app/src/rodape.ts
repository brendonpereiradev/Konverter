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
  botao("Relatar um problema", "discreto", () => relatarAtual()),
  versao,
);

let numero = "";
let pronta: string | null = null;
let procurando = false;
let ocupado = { convertendo: false, comLivros: false };

const situacao = (texto = "") => (versao.textContent = `Versão ${numero}${texto && `, ${texto}`}`);

async function procurar() {
  if (procurando) return;
  procurando = true;
  situacao("procurando atualização");
  try {
    pronta = await nucleo.procurarAtualizacao();
    situacao(pronta ? "" : "em dia");
  } catch {
    situacao("não deu para procurar atualização");
  }
  procurando = false;
  desenharNovidade();
}

/** A atualização fecha o app: não aparece no meio de uma conversão. */
export function avisarRodape(estado: typeof ocupado) {
  ocupado = estado;
  desenharNovidade();
}

function desenharNovidade() {
  if (!pronta) return novidade.replaceChildren();
  const agora = botao("Atualizar agora", "secundario", async () => {
    agora.disabled = true;
    try {
      await nucleo.atualizar();
    } catch (e) {
      novidade.replaceChildren(el("p", { class: "erro" }, nucleo.falha(e).mensagem));
    }
  });
  novidade.replaceChildren(
    el("p", {}, `A versão ${pronta} já foi baixada e entra quando você fechar o Konverter.`),
    ...(ocupado.convertendo ? [] : [agora]),
    ...(ocupado.comLivros && !ocupado.convertendo ? [el("p", { class: "dica" }, "Atualizar agora esvazia a lista de livros.")] : []),
  );
}

export async function iniciarRodape(relatar: () => void) {
  relatarAtual = relatar;
  numero = await getVersion();
  await procurar();
  setInterval(procurar, 6 * HORAS);
}
