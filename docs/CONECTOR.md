# A pasta de um conector

```
conectores/<id>/
  manifest.json     o que o ModBridge precisa saber do jogo
  faixa.svg         o desenho da tela Jogar (nosso, nunca do jogo)
  conhecimento.json as criaturas, os blocos e as palavras do jogo, se o programa precisar deles (`knowledge`)
  compilar.json     como fazer o mod (só não existe em quem não tem mod)
  dados/            as listas do jogo: personagens, itens, mapas, endereços (DADOS.md)
  README.md         para quem mexe no código; o guia de quem joga é do ModBridge
  rust/<crate>/     a DLL, para os jogos que entram por DLL
  dist/             o que foi compilado neste computador; não vai para o commit
```

- **`id`**: o nome completo do jogo, minúsculo e tudo junto (`residentevil4remake`). Não muda depois de publicado.
- **`manifest.json`**: o formato está em [CONTRACTS, "Manifesto do conector"](https://github.com/evmach-os/modbridge/blob/main/docs/CONTRACTS.md). `connector` fica `0.0.0`.
- **`install.noPackage`**: o motivo, em uma frase, quando o mod não pode ser distribuído. A versão sai só com o manifesto, e a tela mostra o motivo.

## `compilar.json`

| Campo | Para quê |
| --- | --- |
| `crate` | A DLL do mod. A proxy é a `mb-proxy` do ModBridge, com o nome que está em `install.proxy` |
| `alvo` | Outro alvo do Rust, como `i686-pc-windows-msvc` num jogo de 32 bits |
| `programas` | Programas do ModBridge que vão junto: `{ "arquivo.exe": "crate" }` |
| `gradle` | A pasta de um mod em Java. O `.jar` é `modbridge-<versão>.jar`. `java`: o JDK mínimo |
| `script` | Um `.ps1` que deixa tudo em `dist` |
| `conferir` | Um `.ps1` que confere o que é versionado pronto, sem o jogo. Recebe a pasta do ModBridge em `MODBRIDGE_RAIZ` |
| `provas` | Testes de `provas/tests` com o bridge inteiro e um jogo de mentira |

Quem compila recebe `MODBRIDGE_VERSAO` (a versão do conector) e `MODBRIDGE_RAIZ` (a pasta do ModBridge em uso).

## Jogo novo

1. Siga [CRIAR-CONECTOR](https://github.com/evmach-os/modbridge/blob/main/docs/CRIAR-CONECTOR.md), no ModBridge: é o guia, com o que todo jogo já nasce tendo.
2. **Extraia as listas do jogo** para `dados/`, antes do código: [DADOS.md](DADOS.md).
3. Crie os outros arquivos acima e ponha os crates em `members`, no `Cargo.toml`.
4. `python ferramentas/conferir.py --modbridge`: o mesmo código que o programa usa lê o manifesto e diz o que está errado.
5. `python ferramentas/pacote.py <id>`: o ModBridge compilado ao lado já mostra o jogo.
