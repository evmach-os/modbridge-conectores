# Conectores do ModBridge

Os mods, um por jogo, que o **[ModBridge](https://github.com/evmach-os/modbridge)** baixa e instala sozinho. **Para jogar, você não precisa de nada daqui:** abra o
ModBridge, vá em **Jogar** e escolha **Preparar** no seu jogo.

| Jogo | Conector | Como entra |
| --- | --- | --- |
| Cyberpunk 2077 | [cyberpunk2077](conectores/cyberpunk2077) | DLL própria |
| Dark Souls III | [darksouls3](conectores/darksouls3) | DLL própria, só offline |
| Minecraft Java | [minecraftjavaedition](conectores/minecraftjavaedition) | mod do Fabric |
| Resident Evil 4 (2005) | [residentevil4](conectores/residentevil4) | DLL própria, de 32 bits |
| Resident Evil 4 (remake) | [residentevil4remake](conectores/residentevil4remake) | DLL própria, monitor ou VR |
| Skyrim Special Edition | [theelderscrolls5skyrimspecialedition](conectores/theelderscrolls5skyrimspecialedition) | plugin do SKSE, só para quem o compila |
| VRChat | [vrchat](conectores/vrchat) | sem mod, pelo OSC do jogo |

Cada jogo tem versão própria (`residentevil4remake-v1.4.0`), e o ModBridge oferece a mais nova que serve à versão dele. A lista que ele lê é o `catalogo.json`, no ramo
[`catalogo`](https://github.com/evmach-os/modbridge-conectores/tree/catalogo), feito pela CI.

*In English: the per-game mods that [ModBridge](https://github.com/evmach-os/modbridge) downloads and installs by itself. Docs are in Brazilian Portuguese.*

## Compilar

O recomendado é ter os três repositórios **na mesma pasta**, um ao lado do outro: `modbridge`, `modbridge-conectores` e, para a IA, `motor-llm`. Assim uma mudança no que é comum pode
ser testada num jogo sem publicar nada, e uma IA que ajuda no código acha sozinha onde cada coisa mora.

```powershell
git clone https://github.com/evmach-os/modbridge
git clone https://github.com/evmach-os/modbridge-conectores
git clone https://github.com/evmach-os/motor-llm      # opcional
cd modbridge-conectores
python ferramentas/pacote.py residentevil4remake       # o mod de um jogo, em conectores/<id>/dist
python ferramentas/vizinho.py ligar                    # usar o ModBridge ao lado, em vez do commit preso
```

Sem o vizinho, tudo compila do mesmo jeito: o commit certo do ModBridge é baixado sozinho.

## Documentação

| Documento | Conteúdo |
| --- | --- |
| [docs/CONECTOR.md](docs/CONECTOR.md) | O que há na pasta de um conector, e como criar um |
| [docs/VERSOES.md](docs/VERSOES.md) | Publicar uma versão, desfazer e o catálogo |
| [AGENTS.md](AGENTS.md) | Regras para a IA que trabalha aqui |
| [No ModBridge](https://github.com/evmach-os/modbridge/tree/main/docs) | O contrato do manifesto, o que já existe pronto e como descobrir um jogo |

## Licença

AGPL-3.0 ou licença comercial da Evmach Tecnologia Ltda, como o ModBridge: [LICENCA.md](LICENCA.md). Código e ideias de outras pessoas: [AVISOS-DE-TERCEIROS.md](AVISOS-DE-TERCEIROS.md).
Os jogos são dos donos deles; este projeto não tem ligação com eles, e nenhum arquivo de jogo está aqui.
