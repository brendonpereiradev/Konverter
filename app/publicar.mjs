// Gera e publica uma versão nos Releases do GitHub. Os apps instalados a
// encontram sozinhos.
//
//   npm run publicar -- 0.2.0 "O que mudou nesta versão"
//   npm run publicar -- 0.2.0 --ensaio     (faz tudo, menos publicar)
import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const raiz = fileURLToPath(new URL("..", import.meta.url));
const chave = join(homedir(), ".tauri", "konverter.key");
const manifesto = join(raiz, "app/src-tauri/Cargo.toml");
const pasta = join(raiz, "target/release/publicar");
const INSTALADOR = "Instalar-Konverter.exe";

const config = JSON.parse(readFileSync(join(raiz, "app/src-tauri/tauri.conf.json"), "utf8"));
const endereco = config.plugins.updater.endpoints[0];
const repo = endereco.match(/^https:\/\/github\.com\/([^/]+\/[^/]+)\//)[1];

const args = process.argv.slice(2);
const ensaio = args.includes("--ensaio");
const [versao, notas = ""] = args.filter((a) => a !== "--ensaio");

function parar(motivo) {
  console.error(`\nParei: ${motivo}`);
  process.exit(1);
}
const rodar = (programa, lista, mais = {}) => execFileSync(programa, lista, { cwd: raiz, stdio: "inherit", ...mais });
const ler = (programa, lista) => execFileSync(programa, lista, { cwd: raiz, encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim();
const tentar = (f) => {
  try {
    return f();
  } catch {
    return undefined;
  }
};
const maior = (a, b) => {
  const [x, y] = [a, b].map((v) => v.split(".").map(Number));
  const i = x.findIndex((n, i) => n !== y[i]);
  return i >= 0 && x[i] > y[i];
};

// ---------------------------------------------------------- antes de começar

if (!/^\d+\.\d+\.\d+$/.test(versao ?? "")) parar('diga a versão, por exemplo: npm run publicar -- 0.2.0 "O que mudou"');
if (!existsSync(chave)) parar(`falta a chave de assinatura em ${chave}. Sem ela, os apps instalados recusam a atualização.`);

const git = tentar(() => ler("git", ["rev-parse", "--is-inside-work-tree"])) === "true";
if (!ensaio) {
  if (!tentar(() => ler("gh", ["repo", "view", repo, "--json", "name"]))) parar(`não encontrei o repositório ${repo}, ou o gh não está conectado.`);
  const ultima = tentar(() => ler("gh", ["release", "view", "--repo", repo, "--json", "tagName", "--jq", ".tagName"]));
  if (ultima && !maior(versao, ultima.replace(/^v/, ""))) parar(`a versão publicada já é a ${ultima}; use um número maior.`);
  if (git && ler("git", ["status", "--porcelain"])) parar("há mudanças sem commit; o código publicado precisa ser o mesmo do instalador.");
}

// -------------------------------------------------------------------- gerar

const antes = readFileSync(manifesto, "utf8");
const depois = antes.replace(/^version = ".*"$/m, `version = "${versao}"`);
writeFileSync(manifesto, depois);
try {
  rodar("cargo", ["test", "--release", "--workspace"]);
  rodar(process.execPath, ["node_modules/@tauri-apps/cli/tauri.js", "build", "--config", '{"bundle":{"createUpdaterArtifacts":true}}'], {
    cwd: join(raiz, "app"),
    env: { ...process.env, TAURI_SIGNING_PRIVATE_KEY: chave, TAURI_SIGNING_PRIVATE_KEY_PASSWORD: "" },
  });
} catch {
  writeFileSync(manifesto, antes);
  parar("os testes ou a geração do instalador falharam; nada foi publicado.");
}

const gerado = join(raiz, `target/release/bundle/nsis/Konverter_${versao}_x64-setup.exe`);
rmSync(pasta, { recursive: true, force: true });
mkdirSync(pasta, { recursive: true });
copyFileSync(gerado, join(pasta, INSTALADOR));
const descricao = {
  version: versao,
  notes: notas,
  pub_date: new Date().toISOString(),
  platforms: {
    "windows-x86_64": {
      signature: readFileSync(`${gerado}.sig`, "utf8"),
      url: `https://github.com/${repo}/releases/download/v${versao}/${INSTALADOR}`,
    },
  },
};
writeFileSync(join(pasta, "latest.json"), JSON.stringify(descricao, null, 2));

if (ensaio) {
  if (antes !== depois) writeFileSync(manifesto, antes);
  console.log(`\nEnsaio pronto em ${pasta}. Nada foi publicado.`);
  process.exit(0);
}

// ----------------------------------------------------------------- publicar

if (git) {
  if (ler("git", ["status", "--porcelain"])) rodar("git", ["commit", "-am", `Versão ${versao}`]);
  rodar("git", ["push"]);
}
const alvo = git ? ["--target", ler("git", ["rev-parse", "HEAD"])] : [];
// O gh só torna a versão visível depois de enviar os dois arquivos.
rodar("gh", ["release", "create", `v${versao}`, "--repo", repo, "--title", `Konverter ${versao}`, "--notes", notas, "--latest", ...alvo, join(pasta, INSTALADOR), join(pasta, "latest.json")]);

// O que os apps vão enxergar, sem usar a conta do GitHub.
for (let i = 0; ; i++) {
  const visto = await fetch(endereco, { cache: "no-store" }).then((r) => (r.ok ? r.json() : undefined), () => undefined);
  if (visto?.version === versao) {
    const r = await fetch(visto.platforms["windows-x86_64"].url, { method: "HEAD" });
    if (!r.ok) parar(`a versão está no ar, mas o instalador respondeu ${r.status}.`);
    break;
  }
  if (i === 10) parar(`publiquei, mas ${endereco} ainda não mostra a versão ${versao}. O repositório é público?`);
  await new Promise((r) => setTimeout(r, 3000));
}
console.log(`\nVersão ${versao} no ar. Instalador: https://github.com/${repo}/releases/latest/download/${INSTALADOR}`);
