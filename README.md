<p align="center">
  <img src="docs/readme/hero.svg" width="100%" alt="Konverter: PDFs, mangás, HQs e webtoons no Kindle, com a letra que você quiser e o gráfico inteiro. A capa é um Kindle verde: ele mostra uma página de PDF espremida, a tela pisca e a página aparece do tamanho certo.">
</p>

<p align="center">
  <a href="https://github.com/brendonpereiradev/konverter/releases/latest/download/Konverter-Setup.exe"><strong>Baixar para Windows</strong></a>
  &nbsp;&nbsp;/&nbsp;&nbsp;
  <a href="docs/Documenta%C3%A7%C3%A3o.md">Documentação</a>
  &nbsp;&nbsp;/&nbsp;&nbsp;
  <a href="https://github.com/brendonpereiradev/konverter/releases">Versões</a>
</p>

Um PDF feito para papel A4 fica minúsculo no Kindle. E, em muita conversão, o gráfico chega sem os nomes dos eixos. O Konverter nasceu de apostilas de faculdade com esses dois problemas: ele refaz o texto como o de um livro comum e leva cada gráfico inteiro, com rótulo e legenda.

![Tela de revisão do Konverter: a página do PDF à esquerda e, à direita, a mesma página dentro de um Kindle verde, com letra grande e o gráfico completo](docs/tela-revisao.png)

O PDF fica de um lado e o resultado do outro. Você confere antes de mandar.

## Texto ou imagem

<img src="docs/readme/formatos.svg" width="100%" alt="Dois Kindles com a mesma página. No formato Texto, a letra cresce, as linhas se arrumam e o gráfico continua inteiro. No formato Imagem, a página fica como no PDF e a letra não muda de tamanho.">

O Konverter olha o arquivo e já sugere o formato. Se uma página específica ficar melhor do outro jeito, troque só ela na revisão.

| Formato | Para quê |
|:--|:--|
| **Texto** | Livros e apostilas em PDF. Tem dicionário e índice |
| **Imagem** | PDFs escaneados ou com layout que precisa ser mantido |
| **Mangá** | Leitura da direita para a esquerda |
| **HQ** | Leitura da esquerda para a direita |
| **Webtoon** | Tira vertical, dividida entre os quadros |

Quadrinhos entram em CBZ, CBR, CB7, ZIP ou como uma pasta de imagens.

## Nada some no caminho

<img src="docs/readme/conferencia.svg" width="100%" alt="Quatro etapas. Desenha a página inteira. Separa o que é letra do que é imagem. Confere se as letras que saíram são as mesmas que entraram. Grava e abre o arquivo pronto para procurar tudo de novo.">

Se a conta das letras não fecha, a página vai inteira, como imagem, e aparece na lista de revisão. O mesmo vale para uma frase que parece interrompida: o trecho fica marcado em amarelo, com o PDF ao lado.

No formato Texto, só fica de fora o que se repete ou enfeita: cabeçalhos de página, molduras e desenhos de fundo.

## Primeiro livro

1. Baixe o [instalador](https://github.com/brendonpereiradev/konverter/releases/latest/download/Konverter-Setup.exe) e abra. O programa não tem assinatura paga, então o Windows pode avisar que o editor é desconhecido. Nesse caso, clique em **Mais informações** e em **Executar assim mesmo**.
2. Arraste os arquivos para a janela, escolha o modelo do Kindle e clique em **Converter**.
3. Olhe as páginas que aparecem em **Revisão**, se houver alguma.
4. Clique em **Enviar**. O Konverter abre o Send to Kindle e a pasta com o livro. Arraste o arquivo para a página e confirme.

> [!TIP]
> Prefere o cabo USB? Clique em **Salvar** e copie o `.mobi` para a pasta `documents` do Kindle.

## Da cor do seu Kindle

![A mesma tela do Konverter nos temas Claro, Verde e Escuro](docs/tela-temas.png)

Claro, Escuro, Verde ou o que o Windows estiver usando. O verde é o do Kindle que aparece lá em cima.

## Também faz

| | |
|:--|:--|
| **Fila** | Converte vários arquivos em sequência. Um PDF com defeito não derruba os outros |
| **Atualização** | Baixa e instala a versão nova sozinho. Com livros na lista, espera você fechar |
| **Suporte** | Gera um ZIP com o histórico e os erros, para você enviar quando algo der errado |

## O que ele não faz

- Não abre PDF com senha nem livro protegido por DRM.
- Não lê letra dentro de foto. PDF escaneado vai no formato Imagem.
- Não envia sozinho para a Amazon. O Send to Kindle não tem uma forma pública de fazer isso, então a última etapa é sua. O limite dele é de 200 MB por arquivo.

## Rodar pelo código

O núcleo é em **Rust**. A janela é feita em **Tauri 2** com TypeScript. Precisa do [Rust](https://rustup.rs), do Node.js e da biblioteca PDFium em `vendor/pdfium/`, que não fica no repositório. A documentação mostra [de onde ela vem](docs/Documenta%C3%A7%C3%A3o.md#pdfium).

```powershell
git clone https://github.com/brendonpereiradev/konverter.git
cd konverter/app
npm install
```

| Comando | O que faz |
|:--|:--|
| `npx tauri dev` | Abre o app em modo de desenvolvimento, dentro de `app/` |
| `npx tauri build` | Gera o executável e o instalador, dentro de `app/` |
| `cargo test` | Executa os testes, que abrem o arquivo gerado e conferem o conteúdo |
| `cargo run --release -- "apostila.pdf" --tipo livro` | Converte pela linha de comando |

As [regras do projeto](docs/Documenta%C3%A7%C3%A3o.md#regras-do-projeto) explicam por que cada página é tratada desse jeito. Leia antes de mexer na conversão.

---

<p align="center">
  <sub>O projeto não tem ligação com a Amazon.<br>Feito por <a href="https://github.com/brendonpereiradev">Brendon Pereira de Souza</a>.</sub>
</p>
