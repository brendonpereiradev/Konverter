// Conversa com a parte em Rust.
import { Channel, invoke } from "@tauri-apps/api/core";

export type Tipo = "livro" | "estudo" | "manga" | "hq" | "webtoon";

export interface Olhada {
  tipo: Tipo;
  paginas: number;
  titulo: string;
  autor: string;
  temTexto: boolean;
}

export interface Aviso {
  pagina: number;
  motivo: string;
  inteira: boolean;
}

export interface Feito {
  paginas: number;
  telas: number;
  imagens: number;
  avisos: Aviso[];
}

export interface Falha {
  mensagem: string;
  semTexto: boolean;
  cancelada: boolean;
}

export interface Encomenda {
  caminho: string;
  tipo: Tipo;
  titulo: string;
  autor: string;
  aparelho: string;
  inteiras: number[];
}

export interface Andamento {
  etapa: string;
  feito: number;
  total: number;
}

export const olhar = (caminho: string) => invoke<Olhada>("olhar", { caminho });

export function converter(id: string, encomenda: Encomenda, aoAndar: (a: Andamento) => void) {
  const andamento = new Channel<{ andamento: Andamento }>();
  andamento.onmessage = (r) => aoAndar(r.andamento);
  return invoke<Feito>("converter", { id, encomenda, andamento });
}

export const cancelar = (id: string) => invoke<void>("cancelar", { id });
export const remover = (id: string) => invoke<void>("remover", { id });
export const enviar = (id: string, titulo: string, loja: string) =>
  invoke<{ pasta: string; nome: string }>("enviar", { id, titulo, loja });
export const salvar = (id: string, destino: string) => invoke<void>("salvar", { id, destino });

export function falha(e: unknown): Falha {
  const f = e && typeof e === "object" && "mensagem" in e ? (e as Falha) : { mensagem: String(e), semTexto: false, cancelada: false };
  // As mensagens do Rust são trechos; aqui viram frases.
  const m = f.mensagem.trim();
  return { ...f, mensagem: m.charAt(0).toUpperCase() + m.slice(1) + (/[.!?]$/.test(m) ? "" : ".") };
}

export interface Recente {
  caminho: string;
  titulo: string;
  quando: string;
  tamanho: number | null;
}

/** Passos e erros que só a tela conhece vão para o registro. */
export const anotar = (evento: string, dados: Record<string, unknown> = {}) =>
  void invoke("anotar", { evento, dados }).catch(() => {});
export const recentes = () => invoke<Recente[]>("recentes");
export const relatar = (caminho: string | null, descricao: string, comOriginal: boolean) =>
  invoke<{ pasta: string; nome: string }>("relatar", { caminho, descricao, comOriginal });

/** Devolve a versão que já está baixada e pronta para entrar. */
export const procurarAtualizacao = () => invoke<string | null>("procurar_atualizacao");
/** Fecha, instala e reabre. `false`: esta versão já falhou assim uma vez. */
export const atualizar = () => invoke<boolean>("atualizar");
