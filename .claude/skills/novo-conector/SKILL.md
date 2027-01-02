---
name: novo-conector
description: Começar o conector de um jogo novo no ModBridge. Use ao criar um conector, ou quando pedirem suporte a um jogo que ainda não tem pasta em conectores/. Primeiro extrai as listas do jogo (personagens, itens, mapas, portas, animações, endereços), depois começa o código.
---

# Conector novo

1. **Leia** o `AGENTS.md` dos dois repositórios, `docs/DADOS.md` daqui e `docs/CRIAR-CONECTOR.md` e `docs/DESCOBRIR-O-JOGO.md` do ModBridge.
2. **Conheça o jogo:** versão, motor, 32 ou 64 bits, DirectX, onde ficam os saves, se tem online ou proteção contra trapaça. Diga à pessoa se algo impedir.
3. **Veja se o motor já tem leitor** no Kit. Se não tiver, escreva o leitor no Kit, sem citar o jogo.
4. **Extraia as listas** para `conectores/<id>/dados/`, com um `extrair.py` e um `LEIA-ME.md` como os de `residentevil4remake`. Tire primeiro tudo o que sai dos arquivos;
   depois, se precisar, abra o jogo com save de prova e avise a pessoa antes.
5. **Confira:** `python ferramentas/listas.py` e `python ferramentas/conferir.py`. Compare alguns números com o jogo ou com as listas da comunidade.
6. **Conte à pessoa** quantas linhas saíram de cada lista e o que falta.
7. **Só então comece o código**, pelo CRIAR-CONECTOR. Para cada número de que precisar, olhe primeiro na lista. Se ela não tiver ou estiver errada, extraia de novo e corrija.

Se mais de uma sessão for trabalhar no jogo, as listas entram na main antes de dividir o trabalho.
