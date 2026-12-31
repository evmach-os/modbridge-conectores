# Como contribuir com um conector

Correções, jogos novos e relatos de problema são bem-vindos. Para algo grande, abra antes uma
[issue](https://github.com/evmach-os/modbridge-conectores/issues/new/choose) para combinarmos o caminho.

## Preparar

Baixe os dois repositórios **lado a lado**:

```powershell
git clone https://github.com/evmach-os/modbridge
git clone https://github.com/evmach-os/modbridge-conectores
cd modbridge-conectores
python ferramentas/pacote.py darksouls3     # compila o mod de um jogo em conectores/darksouls3/dist
```

O ModBridge compilado ao lado acha sozinho o que está em `dist`: abra a tela **Jogar** e instale.

É preciso Python 3.12, Rust estável (MSVC) e, conforme o jogo, o JDK 25 (Minecraft) ou o Visual Studio Build Tools com C++ (Skyrim). O .NET 10 é usado para conferir o
pacote com o mesmo código do ModBridge.

## Regras

- As de [AGENTS.md](AGENTS.md), que valem para pessoas também. O que serve a mais de um jogo é do Kit, que mora no [ModBridge](https://github.com/evmach-os/modbridge).
- **Só mods próprios:** não acrescente mod ou biblioteca de modding de terceiros como dependência.
- **Nenhum arquivo dos jogos no repositório**, nem código descompilado. O que vem do jogo é lido da instalação de quem usa.
- Textos, comentários e documentação em português do Brasil.

Jogo novo: [docs/CONECTOR.md](docs/CONECTOR.md) e o [guia do ModBridge](https://github.com/evmach-os/modbridge/blob/main/docs/CRIAR-CONECTOR.md).

## Pull request

Um assunto por pull request, com o motivo e o que foi testado. A CI testa só os conectores que mudaram. Aceite o [acordo de contribuição](CLA.md) e siga o
[código de conduta](CODE_OF_CONDUCT.md). Falhas de segurança vão por [SECURITY.md](SECURITY.md).
