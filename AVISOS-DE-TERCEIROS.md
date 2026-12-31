# Avisos de terceiros

O que os conectores usam de outros autores. Os textos completos das licenças do que vai nos pacotes estão em
[LICENCAS-DEPENDENCIAS.txt](LICENCAS-DEPENDENCIAS.txt), que acompanha cada um.

## No repositório

| Item | Origem | Licença |
| --- | --- | --- |
| Gradle Wrapper (`conectores/minecraftjavaedition/fabric/gradle/wrapper`) | <https://gradle.org> | Apache-2.0 |

## Nos pacotes

| Item | Para quê | Licença |
| --- | --- | --- |
| [ModBridge](https://github.com/evmach-os/modbridge) | o que é de todos os jogos, com os [avisos dele](https://github.com/evmach-os/modbridge/blob/main/AVISOS-DE-TERCEIROS.md) | AGPL-3.0 ou comercial |
| protobuf-java (Google) | mod do Minecraft | BSD de 3 cláusulas |
| Loader OpenXR (Khronos) e JsonCpp | VR | Apache-2.0 ou MIT; domínio público ou MIT |
| [Streamline](https://github.com/NVIDIA-RTX/Streamline), (c) 2022-2023 NVIDIA, [FidelityFX SDK](https://github.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK), (c) 2026 AMD, e [FidelityFX Super Resolution 2](https://github.com/GPUOpen-Effects/FidelityFX-FSR2), (c) 2022-2023 AMD | formatos e nomes, para conversar com o que o jogo já traz; nenhum código nem DLL deles vai junto | MIT |
| [cyberpunk-vr-port](https://github.com/dariulone/cyberpunk-vr-port), (c) 2026 dariulone | VR do Cyberpunk: onde ficam pontos do motor e como chamar funções dele; o código é nosso | MIT |
| [REFramework](https://github.com/praydog/REFramework), (c) 2019 praydog | Resident Evil 4 (remake): o formato do sistema de tipos da RE Engine, as etapas do quadro e como desenhar o segundo olho; o código é nosso | MIT |
| [re4uhd-modern-controls](https://github.com/TuxLux40/re4uhd-modern-controls), (c) 2026 TuxLux40, e [re4-boshjerns-sdk](https://github.com/boshjerns/re4-boshjerns-sdk), (c) 2026 boshjerns | Resident Evil 4 (2005): onde ficam funções e dados do jogo; o código é nosso | MIT |
| [re4_tweaks](https://github.com/nipkownix/re4_tweaks), (c) 2021 nipkow | Resident Evil 4 (2005): nomes e lugares de dados do jogo; o código é nosso | zlib |
| Bibliotecas Rust | os mods em DLL | [LICENCAS-DEPENDENCIAS.txt](LICENCAS-DEPENDENCIAS.txt) |

## Plugin do Skyrim (compilado por você)

O plugin **não vai no pacote**. Os scripts de `conectores/theelderscrolls5skyrimspecialedition/scripts` baixam estes códigos para o seu computador:

| Item | Para quê | Licença |
| --- | --- | --- |
| [SKSE64](https://github.com/ianpatt/skse64) (Ian Patterson, Stephen Abel, Brendan Borthwick e outros) | carregador do Skyrim e classes do jogo | a dos autores. O `skse64_license.txt` só proíbe o uso pela equipe do Skyrim Together e **não traz permissão expressa para redistribuir**: peça aos autores antes de distribuir o SKSE ou um plugin compilado com ele |
| [ianpatt/common](https://github.com/ianpatt/common), (c) 2006-2020 Ian Patterson | apoio ao SKSE | zlib |
| [Xbyak](https://github.com/herumi/xbyak), (c) 2007 MITSUNARI Shigeo | geração de código, vem com o SKSE | BSD de 3 cláusulas |
| [JSON for Modern C++](https://github.com/nlohmann/json), (c) Niels Lohmann | leitura de JSON | MIT |

Os jogos, o Fabric Loader, o Loom e o Creation Kit ficam na máquina de quem usa, cada um com a sua licença.
