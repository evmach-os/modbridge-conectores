Scriptname MB_Native Hidden
{Funções nativas do ModBridge, registradas pelo plugin SKSE (ModBridge.dll). Desenho: games/skyrim/README.md.
Sem o plugin carregado, as chamadas só registram um erro no log do Papyrus e devolvem o valor padrão.}

; --- Argumentos da ordem (o plugin guarda; "order" = numArg do ModEvent "MB_Order", "index" = posição do argumento)

Actor Function ArgActor(int order, int index) global native
ObjectReference Function ArgRef(int order, int index) global native
Form Function ArgForm(int order, int index) global native
float Function ArgFloat(int order, int index) global native
bool Function ArgBool(int order, int index) global native
string Function ArgString(int order, int index) global native

; --- Respostas e avisos para o plugin

; Fim de uma ordem. Toda ordem recebida pelo MB_ControlQuest responde exatamente uma vez.
Function OrderDone(int order, bool ok, string reason, string kind, string targetState) global native

; O jogo tomou (released = true) ou devolveu (false) o controle de um ator das vagas: "dialogue", "scene", "downed".
Function ControlChanged(Actor who, bool released, string cause) global native

; Escolha da caixa do poder menor: 0 ligar, 1 desligar, 2 dispensar a companheira.
Function PowerMenu(int choice) global native

bool Function IsEnabled() global native

Function Log(string text) global native
