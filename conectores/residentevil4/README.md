# Resident Evil 4 (2005): notas de quem desenvolve

Guia para jogar: [docs/jogos/re4-2005](https://github.com/evmach-os/modbridge/blob/main/docs/jogos/re4-2005/README.md). Código: `conectores/residentevil4/rust/dll`.

| Pergunta | Resposta |
| --- | --- |
| Executável | `Bin32\bio4.exe`, **32 bits**, Steam 254700 |
| Versão | 1.1.0. O arquivo diz sempre 1.0.0: quem decide é a data da compilação (`5A6192E5`) e o tamanho na memória (`0137D000`) |
| Imagem | DirectX 9. O DLSS e os quadros gerados rodam em `modbridge-imagem.exe`, de 64 bits, ao lado |
| Entrada | `dinput8.dll`, a nossa proxy |
| Saves | nuvem da Steam, versão 011 (`mb-loader::steam_saves`) |
| Opções | `config.ini` em Documentos; com o mod, uma cópia |
| Online | não tem |

Compilar: `python ferramentas/pacote.py residentevil4`, na raiz do repositório. Os três arquivos ficam em `dist/Bin32`, fora do git.
