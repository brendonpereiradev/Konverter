# Documentação do Konverter

Como o Konverter funciona por dentro, as regras que ele segue e como publicar uma versão. Para instalar e usar, veja o [README](../README.md).

## Aplicativo

A janela fica em `app/` (Tauri 2, TypeScript sem framework). Ela analisa cada arquivo, sugere o tipo, converte, mostra o PDF ao lado do resultado e separa o livro para envio.

```powershell
cd app; npm install; npx tauri build
```

O instalador sai em `target/release/bundle/nsis/`. Para desenvolver: `npx tauri dev`.

- **O envio usa o site do Send to Kindle**, que aceita EPUB de até 200 MB e não aceita MOBI. O app grava o EPUB em `Documentos\Konverter`, abre a pasta e a página da Amazon; quem arrasta e confirma é a pessoa. Não há API pública para enviar direto.
- **"Salvar"** gera o `.mobi`.
- **Cada conversão roda em outro processo** (o próprio executável, `operario.rs`). Um PDF defeituoso não derruba a janela, e cancelar é imediato.
- **Revisão:** o app lista as páginas com possível erro, destaca o trecho e permite trocar a página pela imagem original.
- **Temas:** as cores ficam em variáveis no começo de `app/src/estilo.css`. "Sistema", "Claro" e "Escuro" usam `light-dark()`; "Verde" troca as variáveis em `:root[data-tema="verde"]`. A barra da janela só conhece claro e escuro.
- `KONVERTER_TESTE=pasta` faz o envio gravar nessa pasta, sem abrir janelas.

### Relatório de problemas

"Suporte" grava um ZIP em `Documentos\Konverter`, que a pessoa envia por conta própria. Ele traz `relatorio.txt` (a descrição, o que foi feito com o livro escolhido e todo o fluxo), os registros das últimas 40 aberturas e, se a pessoa deixar marcado, o arquivo original. O nome da conta do Windows é trocado por `~`.

Para investigar: abra `relatorio.txt`, veja a versão e refaça a conversão do `original/` com o tipo, o aparelho e as páginas `inteiras` da linha `converter`. Em `falhou`, `codigo` é como o operário terminou, e `queixas`, o que ele escreveu antes de cair. O código fica em `registro.rs`.

### Atualização

O app instalado procura uma versão nova nos Releases do GitHub ao abrir e a cada seis horas. Ele baixa em segundo plano e, se a lista estiver vazia, fecha, instala e reabre sozinho. Com algum livro na lista, instala quando a pessoa fechar o app. Se a instalação imediata de uma versão falhar, ela não se repete ao abrir: fica para o fechamento. Só aceita instalador assinado com a chave do projeto e com o número de versão assinado junto. Uma cópia avulsa do executável não se atualiza.

Para publicar uma versão:

```powershell
cd app; npm run publicar -- 0.3.0 "O que mudou nesta versão"
```

O roteiro roda os testes, gera e assina o instalador, cria o Release e confere se o endereço público responde. Com `--ensaio`, para antes de publicar. A versão fica só em `app/src-tauri/Cargo.toml`.

- **A chave de assinatura fica em `~/.tauri/konverter.key`**, fora do projeto. Guarde uma cópia: sem ela, os apps já instalados não aceitam mais atualizações. Nunca a coloque no repositório.
- **O repositório dos Releases precisa ser público**, porque o app baixa sem conta. O endereço está em `tauri.conf.json`.

## Linha de comando

```powershell
cargo run --release -- "apostila.pdf" --tipo livro --aparelho basic
```

- **Entrada:** PDF, CBZ/ZIP, CBR/RAR, CB7/7Z, CBT/TAR ou pasta de imagens.
- **Tipo:** `livro` ou `estudo` para PDF (no app, "Texto" e "Imagem"); `manga`, `hq` ou `webtoon` para quadrinhos.
  - `livro`: texto de verdade, com letra ajustável, dicionário e índice. Diagramas, tabelas e fórmulas vão como imagem. Precisa de texto gravado no PDF.
  - `estudo`: a página como ela é, em telas prontas. Serve para PDF escaneado e para quem quer o layout original.
- **Saída:** `.epub` (padrão, para o Send to Kindle), `.mobi` ou `.azw3` (cabo), pela extensão em `--saida`, que pode se repetir. Por cabo, prefira `.mobi`, para a capa aparecer na biblioteca.
- **`--inteiras 12,57`:** no modo livro, manda essas páginas como imagem.

## Regras do projeto

- **PDF é sempre desenhado por inteiro.** Extrair só as imagens embutidas apaga rótulos e curvas desenhados por cima delas. `tests/fixtures/contornos.pdf` reproduz esse defeito.
- **Nenhuma página some em silêncio.** Se uma página não abre, a conversão para e diz qual foi.
- **`estudo` não descarta nada e não mexe no contraste.** Cabeçalho e rodapé podem mudar de posição, mas continuam lá.
- **Em `estudo`, cada tela sai no tamanho exato do aparelho**, com a coluna de texto centralizada na largura. Imagens menores que a tela ganham faixas pretas no Kindle. Páginas longas continuam na tela seguinte, com corte só em linhas vazias. `--pagina-inteira` mantém uma tela por página, com letra menor.
- **Diagramas formam um bloco com a legenda**, têm escala própria e ficam centralizados.
- **Toda página é conferida.** Cada ponto de tinta tem de aparecer exatamente uma vez nas telas (`tela::conferir`). Se não fechar, ou se a página tiver duas colunas, ela sai inteira em uma tela e o programa avisa.
- **O arquivo final também é conferido** antes de substituir o anterior (`arquivo.rs`). Uma falha nunca deixa um livro incompleto.
- **Imagens têm no máximo 128 KB**, limite do leitor do Kindle. A compressão é nossa (`jpeg.rs`) porque o gerador reduziria a resolução pela metade em páginas densas. PNG seria mais nítido, mas há relatos de páginas em branco em alguns aparelhos.

## Modo livro

O código fica em `src/livro/`: `letras.rs` lê as letras, `pagina.rs` entende cada página, `mod.rs` junta o livro e `epub.rs` escreve o HTML.

- **Tinta que não é letra vira imagem**, com os rótulos que estão dentro ou colados nela. Na dúvida entre texto e imagem, vale a imagem.
- **Moldura não é desenho.** Um traço que corre ao lado de um parágrafo fica de fora; os eixos de um gráfico, que têm a mesma forma, continuam com ele. Caixas com texto centralizado e legenda embaixo são um esquema, e vão como imagem.
- **Linha de parágrafo dentro de uma imagem vira aviso**, porque a contagem de letras não percebe que ela saiu do lugar.
- **Um texto só conta como parte da imagem se couber inteiro no recorte.** Pela metade, ele seria cortado sem ninguém perceber.
- **Texto embaralhado é recusado.** Alguns PDFs mostram uma letra e gravam outra; a proporção de vogais denuncia, e a página vai como imagem. Se for quase tudo, o tipo indicado é `estudo`.
- **Dúvidas viram avisos**, sem mudar o livro: frases que parecem interrompidas e palavras coladas.
- **O que fica de fora, de propósito:** cabeçalhos repetidos (com letra diferente do texto ou afastados dele), molduras, desenhos de fundo e ícones que se repetem em quatro ou mais páginas. Linhas de resposta viram uma só. O número da página impressa vira a marca `[10]`.
- **Conferência:** as letras de cada página têm de bater com as que saíram; se não baterem, a página vai inteira como imagem, com aviso. Depois, o texto e as imagens são procurados no arquivo final.
- **Hífens e espaços duvidosos** ("organi-zação", "gráfi co") são resolvidos com o vocabulário do próprio livro.
- `--html pasta` guarda o texto gerado e o `mapa.txt`, úteis para investigar uma página.

## PDFium

A leitura de PDF usa a biblioteca PDFium, que não fica no repositório. Coloque `pdfium.dll` e `LICENCAS.txt` (as licenças do PDFium, que vão no instalador) em `vendor/pdfium/`, ao lado do executável ou na pasta indicada por `KONVERTER_PDFIUM`. A cópia usada no desenvolvimento é a do pacote `pypdfium2` 5.16.0 (PDFium build 8216).

## Testes

```powershell
cargo test
```

Os testes abrem o arquivo gerado e conferem as imagens que ficaram dentro dele.
