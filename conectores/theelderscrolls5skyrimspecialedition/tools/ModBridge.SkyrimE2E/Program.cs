// ModBridge.SkyrimE2E — roteiros em jogo do plugin do Skyrim (modbridge/docs/verificacao-v0.4/skyrim/VERIFICACAO.md).
// Uso: ModBridge.SkyrimE2E <modo> [args]. Pré-requisito: bridge rodando e o jogo aberto pelo scripts/test-env.ps1.
// Modos: sessions | shot <png> | keys <teclas...> | type <texto> | click <x> <y> | rclick <dx> <dy> | chat <msg>
//        r2|r3|r4|comp <pasta>   (rodada 1)
//        comp2|ctl|combat|avatar|hands|interact <pasta>   (rodada 2)
//        objects|loot|mine|craft|unlock|torch <pasta> [args]   (rodada 3: protocolo 1.9 complemento)
//        events <ms> [prefixo]
//        rodada final (v0.5; roteiros em VERIFICACAO.md, "Roteiros da rodada final"):
//        mv <pasta> | mvh <pasta> <x> <y> <z> | mvdoor <pasta> <porta> | chest50 <pasta> | mine <pasta> |
//        craft <pasta> | cloth <pasta> [avatar] | kael <pasta>
using Grpc.Core;
using ModBridge.Protocol.V1;
using ModBridge.Sdk;
using V = ModBridge.Protocol.V1.Vec3;

System.Globalization.CultureInfo.DefaultThreadCurrentCulture = System.Globalization.CultureInfo.InvariantCulture;
System.Globalization.CultureInfo.CurrentCulture = System.Globalization.CultureInfo.InvariantCulture;
var mode = args.Length > 0 ? args[0] : "sessions";
await using var client = await ModBridgeClient.ConnectAsync();
var raw = client.Raw;
const string Win = "Skyrim Special Edition";
int pass = 0, fail = 0;
var events = new List<Event>();
var cts = new CancellationTokenSource();

var sessions = (await raw.Session.ListSessionsAsync(new ListSessionsRequest())).Sessions;
foreach (var s in sessions) Console.WriteLine($"sessão {s.Id} game={s.Game} {s.GameVersion} inst={s.InstanceId} proto={s.ProtocolVersion} caps={s.Capabilities.Count}");
var session = sessions.FirstOrDefault(s => s.Game == "skyrim")?.Id ?? "";

if (session != "")
{
    var sub = raw.Events.Subscribe(new SubscribeRequest { Session = session }, cancellationToken: cts.Token);
    _ = Task.Run(async () =>
    {
        try { await foreach (var e in sub.ResponseStream.ReadAllAsync(cts.Token)) lock (events) events.Add(e); } catch { }
    });
}

string Fmt(V? v) => v is null ? "-" : $"({v.X:F2}, {v.Y:F2}, {v.Z:F2})";
string Show(Value v) => v.KindCase switch
{
    Value.KindOneofCase.StringValue => v.StringValue,
    Value.KindOneofCase.DoubleValue => v.DoubleValue.ToString("0.##"),
    Value.KindOneofCase.IntValue => v.IntValue.ToString(),
    Value.KindOneofCase.BoolValue => v.BoolValue.ToString(),
    Value.KindOneofCase.Vec3Value => Fmt(v.Vec3Value),
    _ => v.ToString(),
};
string Data(CommandReply r) => string.Join(" ", r.Data.Select(kv => $"{kv.Key}={Show(kv.Value)}"));

async Task<T?> Step<T>(string name, Func<Task<T>> f, Func<T, string>? describe = null)
{
    try
    {
        var r = await f();
        var ok = r is not CommandReply cr || cr.Code == ResultCode.Ok;
        Console.WriteLine($"[{(ok ? "OK" : "FALHA")}] {name}: {(describe is null ? r?.ToString() : describe(r))}");
        if (ok) pass++; else fail++;
        return r;
    }
    catch (Exception e)
    {
        Console.WriteLine($"[FALHA] {name}: {e.GetType().Name}: {e.Message}");
        fail++;
        return default;
    }
}
void Check(string name, bool ok, string detail = "")
{
    Console.WriteLine($"[{(ok ? "OK" : "FALHA")}] {name} {detail}");
    if (ok) pass++; else fail++;
}
async Task Shot(string path)
{
    await Step($"print {Path.GetFileName(path)}", async () =>
    {
        var r = await client.Media.CaptureScreenshotAsync(ScreenshotOptions.ForWindow(Win) with { SaveFile = false });
        await File.WriteAllBytesAsync(path, r.Data);
        return $"{r.Width}x{r.Height}";
    }, s => s!);
}
// Teclas por dentro do jogo ([dev] chat_input do plugin: "//press <evento>", "//close <menu>"): o jogo roda sem foco,
// atrás das outras janelas, e os roteiros não mandam teclado nem mouse reais (nem roubam o foco).
async Task Keys(params string[] keys)
{
    foreach (var k in keys)
    {
        string? msg = k.ToUpperInvariant() switch
        {
            "E" => "//press Activate",
            "F" => "//press Toggle POV",
            "SPACE" => "//press Jump",
            "R" => "//press Ready Weapon",
            "C" or "CTRL" => "//press Sneak",
            "TAB" or "ESCAPE" => "//close Dialogue Menu",
            _ => null,
        };
        if (msg is null) { Check($"tecla {k}", false, "sem equivalente por dentro do jogo"); continue; }
        await Step($"tecla {k} ({msg})", async () => await raw.Player.ChatAsync(new ChatRequest { Session = session, Message = msg }), r => $"{r!.Code} {r.Message}");
        await Task.Delay(80);
    }
}
void DumpEvents(string prefix = "")
{
    lock (events)
    {
        var groups = events.GroupBy(e => e.Type).Select(g => $"{g.Key}×{g.Count()}");
        Console.WriteLine($"   eventos: {string.Join(", ", groups)}");
        foreach (var e in events.Where(e => prefix == "" || e.Type.StartsWith(prefix)).TakeLast(12))
            Console.WriteLine($"     {e.Type} src={e.Source?.Id} tgt={e.Target?.Id} {string.Join(" ", e.Data.Select(kv => $"{kv.Key}={Show(kv.Value)}"))}");
    }
}

var outDir = args.Length > 1 ? args[1] : ".";
switch (mode)
{
    case "sessions":
        if (session != "")
        {
            var caps = await raw.Session.GetCapabilitiesAsync(new GetCapabilitiesRequest { Session = session });
            foreach (var c in caps.Capabilities) Console.WriteLine($"  {c.Name} {string.Join(" ", c.Params.Select(kv => $"{kv.Key}={Show(kv.Value)}"))}");
        }
        break;
    case "shot": await Shot(args[1]); break;
    case "keys": await Keys(args[1..]); break;
    case "click" or "rclick" or "type" when Environment.GetEnvironmentVariable("MB_E2E_REAL_INPUT") != "1":
        Check(args[0], false, "mouse/teclado reais roubam o foco do usuário; só com MB_E2E_REAL_INPUT=1");
        break;
    case "click":
        {
            var req = new SendMouseRequest { FocusWindow = Win };
            req.Actions.Add(new MouseAction { Type = MouseActionType.MoveAbsolute, X = int.Parse(args[1]), Y = int.Parse(args[2]) });
            req.Actions.Add(new MouseAction { Type = MouseActionType.ButtonTap, Button = "left", HoldMs = 60 });
            await Step("click", async () => await raw.Input.SendMouseAsync(req), r => r!.Code.ToString());
        }
        break;
    case "rclick":
        {
            var req = new SendMouseRequest { FocusWindow = Win };
            req.Actions.Add(new MouseAction { Type = MouseActionType.MoveRelative, X = int.Parse(args[1]), Y = int.Parse(args[2]) });
            req.Actions.Add(new MouseAction { Type = MouseActionType.ButtonTap, Button = "left", HoldMs = 80 });
            await Step("rclick", async () => await raw.Input.SendMouseAsync(req), r => r!.Code.ToString());
        }
        break;
    case "type":
        await Step("digitar", async () => await raw.Input.SendKeysAsync(new SendKeysRequest { FocusWindow = Win, Text = args[1], IntervalMs = 40 }), r => r!.Code.ToString());
        break;
    case "chat":
        await Step("chat", async () => await raw.Player.ChatAsync(new ChatRequest { Session = session, Message = args[1] }), r => $"{r!.Code} {r.Message} {Data(r)}");
        break;
    case "r2": await R2(); break;
    case "r3": await R3(); break;
    case "r4": await R4(); break;
    case "comp": await Comp(); break;
    case "comp2": await Comp2(); break;
    case "objs":  // objs <raio> [kind...]: só lista (para escolher alvos)
        await ListObjects(double.Parse(args[1], System.Globalization.CultureInfo.InvariantCulture), args[2..]);
        break;
    case "goto":  // goto <id> [m]: leva o jogador (e a companheira, se houver) para perto do objeto, do lado de onde ele está
        {
            var all = await raw.World.GetObjectsAsync(new GetObjectsRequest { Session = session, RadiusM = 64, Limit = 256 });
            var o = all.Objects.FirstOrDefault(x => x.Id == args[1]);
            if (o is null) { Check($"objeto {args[1]} por perto", false); break; }
            double m = args.Length > 2 ? double.Parse(args[2], System.Globalization.CultureInfo.InvariantCulture) : 1.5;
            var me = await Me();
            double dx = me.Position.X - o.Position.X, dy = me.Position.Y - o.Position.Y, len = Math.Max(0.01, Math.Sqrt(dx * dx + dy * dy));
            var spot = new V { X = o.Position.X + dx / len * m, Y = o.Position.Y + dy / len * m, Z = o.Position.Z + 0.5 };
            await Step($"Teleport perto de {o.Id} \"{o.Name}\"", async () => await raw.Player.TeleportAsync(new TeleportRequest { Session = session, Position = spot }), r => r!.Code.ToString());
            await Task.Delay(800);
            await raw.Player.LookAsync(new LookRequest { Session = session, Position = o.Position, DurationMs = 0 });
            var list = await raw.Companion.ListCompanionsAsync(new ListCompanionsRequest { Session = session });
            if (list.Companions.Count > 0) await Console_($"{list.Companions[0].Ref.Id.Replace("0x", "")}.moveto player");
        }
        break;
    case "av1":   // av1 <pasta> <avatar|default> [print]: aplica o avatar na companheira e tira o print de frente
    case "shotc": // shotc <pasta> <print>: print de frente com a companheira (ela na frente do jogador, olhando)
        {
            Directory.CreateDirectory(outDir);
            var cc = await EnsureCompanion();
            if (cc is null) break;
            if (args[0] == "av1")
            {
                var ar = await Order($"appearance {args[2]}", cc.Ref.Id, q => q.Appearance = new CompanionAppearance { Avatar = args[2] });
                await Task.Delay(2500);
                // Troca de esqueleto: a companheira é outra referência (companion_id na resposta).
                var cl2 = await raw.Companion.ListCompanionsAsync(new ListCompanionsRequest { Session = session });
                if (cl2.Companions.Count > 0 && cl2.Companions[0].Ref.Id != cc.Ref.Id)
                {
                    Console.WriteLine($"[info] companheira trocada: {cc.Ref.Id} -> {cl2.Companions[0].Ref.Id}");
                    cc = cl2.Companions[0];
                }
            }
            await Order("wait", cc.Ref.Id, r => r.Wait = new CompanionWait());
            await FaceEachOther(cc.Ref.Id, 2.6);
            string shot = args[0] == "av1" ? (args.Length > 3 ? args[3] : $"av-{args[2]}") : args[2];
            await Shot(Path.Combine(outDir, shot + ".png"));
            await Order("follow", cc.Ref.Id, r => r.Follow = new CompanionFollow());
        }
        break;
    case "ccon":  // ccon <comando...>: comando de console na companheira (ex.: ccon damageav health 2000)
        {
            var cl = await raw.Companion.ListCompanionsAsync(new ListCompanionsRequest { Session = session });
            if (cl.Companions.Count == 0) { Check("há companheira", false); break; }
            await Console_($"{cl.Companions[0].Ref.Id.Replace("0x", "")}.{string.Join(" ", args[1..])}");
        }
        break;
    case "turn":  // gira o jogador (graus de yaw), para apontar o roteiro para um lugar aberto
        await raw.Player.LookAsync(new LookRequest { Session = session, Delta = new Rotation { Yaw = float.Parse(args[1], System.Globalization.CultureInfo.InvariantCulture) }, DurationMs = 0 });
        break;
    case "ctl": await Ctl(); break;
    case "combat": await Combat(); break;
    case "avatar": await Avatars(); break;
    case "hands": await Hands(); break;
    case "interact": await Interact(); break;
    case "objects": await Objects(); break;
    case "loot": await Loot(); break;
    case "mine": await Mine(); break;
    case "craft": await Craft(); break;
    case "unlock": await Unlock(); break;
    case "torch": await Torch(); break;
    case "mv": await MoveDistances(); break;
    case "where":  // where [raio]: jogador, NPCs (posição e distância) e objetos com posição, para escolher destinos
        {
            var me0 = await Me();
            Console.WriteLine($"   jogador {Fmt(me0.Position)} yaw={me0.Rotation.Yaw:F0} mundo {me0.World}");
            double r = args.Length > 1 ? double.Parse(args[1], System.Globalization.CultureInfo.InvariantCulture) : 64;
            var ns = await raw.Npc.ListNpcsAsync(new ListNpcsRequest { Session = session, RadiusM = r, Limit = 40 });
            foreach (var x in ns.Npcs) Console.WriteLine($"   npc {x.Ref.Id} {Fmt(x.Position)} d={Dist2D(x.Position, me0.Position):F1}");
            var os = await raw.World.GetObjectsAsync(new GetObjectsRequest { Session = session, RadiusM = Math.Min(64, r), Limit = 256 });
            foreach (var x in os.Objects) Console.WriteLine($"   obj {x.Id} {x.Kind} \"{x.Name}\" {Fmt(x.Position)} d={Dist2D(x.Position, me0.Position):F1}");
        }
        break;
    case "mvpos":  // mvpos <pasta> <nome> <x> <y> <z> [run]: percurso real até um ponto alcançável (posição de um NPC ou
                   // objeto na rua), contornando casas/cercas; prints no caminho e na chegada
        {
            Directory.CreateDirectory(outDir);
            lock (events) events.Clear();
            var cp = await EnsureCompanion();
            if (cp is null) break;
            var ci = System.Globalization.CultureInfo.InvariantCulture;
            var tg = new V { X = double.Parse(args[3], ci), Y = double.Parse(args[4], ci), Z = double.Parse(args[5], ci) };
            var c0 = await Npc(cp.Ref.Id);
            Console.WriteLine($"   ela em {Fmt(c0.Position)}, alvo a {Dist2D(c0.Position, tg):F1} m em linha reta");
            var (fp, sp) = await MoveAndWait(cp.Ref.Id, tg, args.Length > 6, $"mvpos-{args[2]}");
            var cnp = await Npc(cp.Ref.Id);
            Check($"percurso {args[2]}: success, ≤ 2,5 m", fp is not null && fp.Data["success"].BoolValue && Dist2D(cnp.Position, tg) <= 2.5, $"d={Dist2D(cnp.Position, tg):F1} m em {sp:F0} s");
            await FaceEachOther(cp.Ref.Id, 3.0);
            await Shot(Path.Combine(outDir, $"mvpos-{args[2]}-chegou.png"));
        }
        break;
    case "tp":  // tp <x> <y> <z> (metros): leva o jogador até lá (para pôr o roteiro num lugar plano)
        {
            var ci = System.Globalization.CultureInfo.InvariantCulture;
            await Step("teleport", async () => await raw.Player.TeleportAsync(new TeleportRequest { Session = session, Position = new V { X = double.Parse(args[1], ci), Y = double.Parse(args[2], ci), Z = double.Parse(args[3], ci) } }), r => r!.Code.ToString());
        }
        break;
    case "mvone":  // mvone <pasta> <m> [run]: um move_to à frente do jogador (diagnóstico)
        {
            Directory.CreateDirectory(outDir);
            lock (events) events.Clear();
            var c1 = await EnsureCompanion();
            if (c1 is null) break;
            var st = await Me();
            var tg = Ahead(st, double.Parse(args[2], System.Globalization.CultureInfo.InvariantCulture), 0);
            var (f1, s1) = await MoveAndWait(c1.Ref.Id, tg, args.Length > 3, "mvone");
            var cn1 = await Npc(c1.Ref.Id);
            Check("mvone", f1 is not null && f1.Data["success"].BoolValue && Dist2D(cn1.Position, tg) <= 2.5, $"d={Dist2D(cn1.Position, tg):F1} em {s1:F0} s");
        }
        break;
    case "mvh": await MoveHeight(); break;
    case "mvdoor": await MoveDoor(); break;
    case "chest50": await Chest50(); break;
    case "cloth": await Cloth(); break;
    case "persist": await Persist(); break;
    case "lookc":  // lookc <arquivo>: o jogador olha para a companheira (sem sair do lugar) e tira o print
        {
            var cl = await raw.Companion.ListCompanionsAsync(new ListCompanionsRequest { Session = session });
            if (cl.Companions.Count > 0) await raw.Player.LookAsync(new LookRequest { Session = session, EntityId = cl.Companions[0].Ref.Id, DurationMs = 0 });
            await Task.Delay(500);
            await Shot(args[1]);
        }
        break;
    case "closes":  // closes <pasta> <prefixo>: ela parada; prints de frente a 0,9 m (cabelo) e 1,4 m (tecido), sem mudar o lugar
        {
            Directory.CreateDirectory(outDir);
            var cc = await EnsureCompanion();
            if (cc is null) break;
            await Order("wait", cc.Ref.Id, r => r.Wait = new CompanionWait());
            await Task.Delay(1500);
            foreach (var (m, nm) in new[] { (0.9, "tecido"), (1.4, "cabelo") })
            {
                var cs = await Npc(cc.Ref.Id);
                double yw = cs.Rotation.Yaw * Math.PI / 180;
                await raw.Player.TeleportAsync(new TeleportRequest { Session = session, Position = new V { X = cs.Position.X + Math.Sin(yw) * m, Y = cs.Position.Y + Math.Cos(yw) * m, Z = cs.Position.Z + 0.3 } });
                await Task.Delay(700);
                await raw.Player.LookAsync(new LookRequest { Session = session, EntityId = cc.Ref.Id, DurationMs = 0 });
                await Task.Delay(400);
                await Shot(Path.Combine(outDir, $"{args[2]}-close-{nm}.png"));
            }
        }
        break;
    case "talk":  // talk <npcId> [ms]: o jogador vai até o NPC, olha e ativa (diálogo por dentro do jogo); dump das falas
        {
            lock (events) events.Clear();
            var n0 = await Npc(args[1]);
            var me0 = await Me();
            var dir = Math.Atan2(n0.Position.X - me0.Position.X, n0.Position.Y - me0.Position.Y);
            await raw.Player.TeleportAsync(new TeleportRequest { Session = session, Position = new V { X = n0.Position.X - Math.Sin(dir) * 1.6, Y = n0.Position.Y - Math.Cos(dir) * 1.6, Z = n0.Position.Z + 0.3 } });
            await Task.Delay(1000);
            await raw.Player.LookAsync(new LookRequest { Session = session, EntityId = args[1], DurationMs = 0 });
            await Task.Delay(800);
            await Keys("E");
            await Task.Delay(args.Length > 2 ? int.Parse(args[2]) : 9000);
            DumpEvents("dialogue");
            DumpEvents("companion.control");
            await Keys("ESCAPE");
            await Task.Delay(1500);
        }
        break;
    case "poses": await Poses(); break;
    case "anim":  // anim <evento...>: manda eventos de animação para a companheira (para achar os que o grafo aceita)
        {
            var cl = await raw.Companion.ListCompanionsAsync(new ListCompanionsRequest { Session = session });
            foreach (var ev in args[1..])
                await Step($"anim {ev}", async () => await raw.Npc.PlayAnimationAsync(new PlayAnimationRequest { Session = session, NpcId = cl.Companions[0].Ref.Id, Animation = ev }), r => $"{r!.Code} {r.Message}");
        }
        break;
    case "kael": await Kael(); break;
    case "events":
        await Task.Delay(int.Parse(args[1]));
        DumpEvents(args.Length > 2 ? args[2] : "");
        break;
}
cts.Cancel();
Console.WriteLine($"== {pass} ok, {fail} falha(s)");
return;

async Task R2()
{
    Directory.CreateDirectory(outDir);
    var players = await Step("GetPlayers", async () => await raw.Player.GetPlayersAsync(new GetPlayersRequest { Session = session }),
        r => string.Join("; ", r!.Players.Select(p => $"{p.Ref.Id} \"{p.Name}\" pos={Fmt(p.Position)} yaw={p.Rotation?.Yaw:F1} pitch={p.Rotation?.Pitch:F1} hp={p.Health:F0}/{p.MaxHealth:F0} world={p.World} params=[{string.Join(" ", p.Parameters.Select(kv => $"{kv.Key}={Show(kv.Value)}"))}] extra=[{string.Join(" ", p.Extra.Select(kv => $"{kv.Key}={Show(kv.Value)}"))}]")));
    var me = players?.Players.FirstOrDefault();
    if (me is null) return;
    var world = await Step("GetWorld", async () => await raw.World.GetWorldAsync(new GetWorldRequest { Session = session }),
        w => $"world={w!.World} time={w.TimeOfDayMs / 3600000.0:F2}h weather={w.Weather} save={w.SaveId} \"{w.SaveName}\" extra=[{string.Join(" ", w.Extra.Select(kv => $"{kv.Key}={Show(kv.Value)}"))}]");
    await Shot(Path.Combine(outDir, "r2-0-inicio.png"));

    // Mira suave: gira 90° à direita (tempo automático) e volta instantâneo.
    var t0 = DateTime.UtcNow;
    var lk = await Step("Look delta yaw +90 (auto)", async () => await raw.Player.LookAsync(new LookRequest { Session = session, Delta = new Rotation { Yaw = 90 } }), r => $"{r!.Code} {Data(r)} em {(DateTime.UtcNow - t0).TotalMilliseconds:F0} ms");
    var p1 = (await raw.Player.GetPlayersAsync(new GetPlayersRequest { Session = session })).Players[0];
    Check("yaw girou ~90°", Math.Abs(((p1.Rotation.Yaw - me.Rotation.Yaw + 540) % 360) - 180 - 90) < 3, $"antes={me.Rotation.Yaw:F1} depois={p1.Rotation.Yaw:F1}");
    await Step("Look rotation pitch 20 (1000 ms)", async () => await raw.Player.LookAsync(new LookRequest { Session = session, Rotation = new Rotation { Yaw = me.Rotation.Yaw, Pitch = 20 }, DurationMs = 1000 }), r => $"{r!.Code} {Data(r)}");
    await Step("Look rotation volta (0 ms)", async () => await raw.Player.LookAsync(new LookRequest { Session = session, Rotation = new Rotation { Yaw = me.Rotation.Yaw, Pitch = 0 }, DurationMs = 0 }), r => $"{r!.Code} {Data(r)}");

    // Andar 2 s para frente.
    await Step("SetMovement forward 1 por 2 s", async () => await raw.Player.SetMovementAsync(new SetMovementRequest { Session = session, Forward = 1, DurationMs = 2000 }), r => $"{r!.Code} {Data(r)}");
    await Task.Delay(2600);
    var p2 = (await raw.Player.GetPlayersAsync(new GetPlayersRequest { Session = session })).Players[0];
    var moved = Math.Sqrt(Math.Pow(p2.Position.X - me.Position.X, 2) + Math.Pow(p2.Position.Y - me.Position.Y, 2));
    Check("andou", moved > 1.0, $"deslocamento {moved:F2} m {Fmt(me.Position)} → {Fmt(p2.Position)}");
    await Shot(Path.Combine(outDir, "r2-1-andou.png"));

    await Step("Jump", async () => await raw.Player.JumpAsync(new JumpRequest { Session = session }), r => r!.Code.ToString());
    await Task.Delay(150);
    var pj = (await raw.Player.GetPlayersAsync(new GetPlayersRequest { Session = session })).Players[0];
    Check("subiu no pulo", pj.Position.Z > p2.Position.Z + 0.1, $"z {p2.Position.Z:F2} → {pj.Position.Z:F2}");
    await Task.Delay(1200);

    await Step("Attack", async () => await raw.Player.AttackAsync(new AttackRequest { Session = session }), r => $"{r!.Code} {Data(r)}");
    await Task.Delay(800);
    await Step("UseItem off 300 ms", async () => await raw.Player.UseItemAsync(new UseItemRequest { Session = session, Hand = "off", HoldMs = 300 }), r => $"{r!.Code} {Data(r)}");
    await Task.Delay(800);

    await Step("Chat (notificação)", async () => await raw.Player.ChatAsync(new ChatRequest { Session = session, Message = "Olá do ModBridge!" }), r => $"{r!.Code} {Data(r)}");
    await Task.Delay(300);
    await Shot(Path.Combine(outDir, "r2-2-notificacao.png"));
    await Step("Chat /player.additem 0xF 100 (console)", async () => await raw.Player.ChatAsync(new ChatRequest { Session = session, Message = "/player.additem 0000000F 100" }), r => $"{r!.Code} {r.Message} {Data(r)}");
    await Step("Chat /player.additem iron sword 12EB7", async () => await raw.Player.ChatAsync(new ChatRequest { Session = session, Message = "/player.additem 00012EB7 1" }), r => $"{r!.Code} {Data(r)}");

    var inv = await Step("GetInventory", async () => await raw.Player.GetInventoryAsync(new GetInventoryRequest { Session = session }),
        i => $"main={i!.MainHand?.Id} off={i.OffHand?.Id} armor={i.Armor.Count} backpack={i.Backpack.Count} gold={(i.Extra.TryGetValue("gold", out var g) ? Show(g) : "?")} itens: {string.Join(", ", i.Backpack.Take(10).Select(x => $"{x.Name}×{x.Count}[{string.Join("/", x.Kinds)}]"))}");
    Check("ouro chegou (≥100)", inv is not null && inv.Extra.TryGetValue("gold", out var gold) && gold.IntValue >= 100);

    await Step("Teleport +3 m em x", async () => await raw.Player.TeleportAsync(new TeleportRequest { Session = session, Position = new V { X = p2.Position.X + 3, Y = p2.Position.Y, Z = p2.Position.Z + 0.5 }, KeepRotation = true }), r => $"{r!.Code} {r.Message} {Data(r)}");
    await Task.Delay(800);
    var p3 = (await raw.Player.GetPlayersAsync(new GetPlayersRequest { Session = session })).Players[0];
    Check("teleporte", Math.Abs(p3.Position.X - (p2.Position.X + 3)) < 0.5, $"{Fmt(p3.Position)}");

    await Step("SetTime 22h", async () => await raw.World.SetTimeAsync(new SetTimeRequest { Session = session, TimeOfDayMs = 22 * 3600000L }), r => $"{r!.Code} {Data(r)}");
    var w2 = await raw.World.GetWorldAsync(new GetWorldRequest { Session = session });
    Check("hora lida de volta", Math.Abs(w2.TimeOfDayMs / 3600000.0 - 22) < 0.1, $"{w2.TimeOfDayMs / 3600000.0:F2}h");
    await Step("SetWeather rain", async () => await raw.World.SetWeatherAsync(new SetWeatherRequest { Session = session, Weather = "rain" }), r => $"{r!.Code} {r.Message} {Data(r)}");
    await Task.Delay(1500);
    var w3 = await raw.World.GetWorldAsync(new GetWorldRequest { Session = session });
    Check("clima lido de volta", w3.Weather == "rain", $"weather={w3.Weather}");
    await Shot(Path.Combine(outDir, "r2-3-noite-chuva.png"));
    await Step("SetTime 12h", async () => await raw.World.SetTimeAsync(new SetTimeRequest { Session = session, TimeOfDayMs = 12 * 3600000L }), r => r!.Code.ToString());
    await Step("SetWeather clear", async () => await raw.World.SetWeatherAsync(new SetWeatherRequest { Session = session, Weather = "clear" }), r => r!.Code.ToString());
    DumpEvents();
}

async Task R3()
{
    Directory.CreateDirectory(outDir);
    var npcs = await Step("ListNpcs 40 m", async () => await raw.Npc.ListNpcsAsync(new ListNpcsRequest { Session = session, RadiusM = 40, IncludeGoals = true, Limit = 10 }),
        r => $"{r!.Npcs.Count} NPCs: {string.Join("; ", r.Npcs.Select(n => $"{n.Ref.Id} \"{n.Name}\" {n.Type} d={(n.Extra.TryGetValue("distance_m", out var d) ? Show(d) : "?")} tags={string.Join("/", n.Tags)} goal={n.Goals.FirstOrDefault()?.Name} tgt={n.Target?.Id}"))}");
    var first = npcs?.Npcs.FirstOrDefault();
    if (first is not null)
    {
        await Step($"GetNpc {first.Ref.Id}", async () => await raw.Npc.GetNpcAsync(new GetNpcRequest { Session = session, NpcId = first.Ref.Id }),
            n => $"\"{n!.Name}\" hp={n.Health:F0} pose={n.Pose} params={n.Parameters.Count} extra=[{string.Join(" ", n.Extra.Select(kv => $"{kv.Key}={Show(kv.Value)}"))}] goals=[{string.Join(", ", n.Goals.Select(g => g.Name))}]");
    }
    var me = (await raw.Player.GetPlayersAsync(new GetPlayersRequest { Session = session })).Players[0];
    var perc = await Step("GetPerception (jogador)", async () => await raw.Perception.GetPerceptionAsync(new GetPerceptionRequest { Session = session, ObserverId = me.Ref.Id }),
        r => $"vistos={r!.Seen.Count}: {string.Join("; ", r.Seen.Take(6).Select(s => $"{s.Entity.Id} d={s.Distance:F1} ang={s.AngleDeg:F0} los={s.LineOfSight}"))}");

    // Spawn de um lobo (WolfGrey? use 0x23ABE "Wolf") à frente do jogador e de um galinha (0xA91A0 Chicken).
    double yaw = me.Rotation.Yaw * Math.PI / 180;
    var front = new V { X = me.Position.X + Math.Sin(yaw) * 4, Y = me.Position.Y + Math.Cos(yaw) * 4, Z = me.Position.Z + 0.5 };
    var spawned = await Step("SpawnEntity Skyrim.esm|0x0A91A0 (galinha)", async () => await raw.World.SpawnEntityAsync(new SpawnEntityRequest { Session = session, Type = "Skyrim.esm|0x0A91A0", Position = front }),
        e => $"{e!.Ref.Id} \"{e.Name}\" {e.Type} pos={Fmt(e.Position)}");
    await Task.Delay(1500);
    await Shot(Path.Combine(outDir, "r3-0-spawn.png"));
    if (spawned is not null)
    {
        await Step("SetEntityParameters graph:bAnimationDriven=false", async () =>
        {
            var req = new SetEntityParametersRequest { Session = session, EntityId = spawned.Ref.Id };
            req.Parameters["graph:bAnimationDriven"] = new Value { BoolValue = false };
            return await raw.World.SetEntityParametersAsync(req);
        }, r => $"{r!.Code} {r.Message}");
        await Step("Perception da galinha", async () => await raw.Perception.GetPerceptionAsync(new GetPerceptionRequest { Session = session, ObserverId = spawned.Ref.Id }),
            r => $"vistos={r!.Seen.Count} {string.Join("; ", r.Seen.Take(4).Select(s => $"{s.Entity.Id} los={s.LineOfSight}"))}");
        await Step("Despawn", async () => await raw.World.DespawnAsync(new DespawnRequest { Session = session, EntityId = spawned.Ref.Id }), r => $"{r!.Code} {r.Message}");
        await Task.Delay(1000);
    }
    if (first is not null)
        await Step($"PlayAnimation IdleWave em {first.Ref.Id}", async () => await raw.Npc.PlayAnimationAsync(new PlayAnimationRequest { Session = session, NpcId = first.Ref.Id, Animation = "IdleWave" }), r => $"{r!.Code} {r.Message}");
    await Task.Delay(1000);
    DumpEvents();
}

async Task R4()
{
    Directory.CreateDirectory(outDir);
    lock (events) events.Clear();
    // quest.updated: inicia "Take Up Arms" (Companheiros) pelo console.
    await Step("/setstage C00 10", async () => await raw.Player.ChatAsync(new ChatRequest { Session = session, Message = "/setstage C00 10" }), r => $"{r!.Code} {Data(r)}");
    await Task.Delay(2500);
    await Shot(Path.Combine(outDir, "r4-0-missao.png"));
    // dialogue.line: mira no NPC mais perto e aperta E (ativar).
    var npcs = await raw.Npc.ListNpcsAsync(new ListNpcsRequest { Session = session, RadiusM = 15, Limit = 1 });
    var n = npcs.Npcs.FirstOrDefault();
    if (n is not null)
    {
        Console.WriteLine($"   NPC mais perto: {n.Ref.Id} \"{n.Name}\"");
        var me = (await raw.Player.GetPlayersAsync(new GetPlayersRequest { Session = session })).Players[0];
        var d = Math.Sqrt(Math.Pow(n.Position.X - me.Position.X, 2) + Math.Pow(n.Position.Y - me.Position.Y, 2));
        if (d > 2.5)
        {
            var dir = Math.Atan2(n.Position.X - me.Position.X, n.Position.Y - me.Position.Y);
            await Step("Teleport perto do NPC", async () => await raw.Player.TeleportAsync(new TeleportRequest { Session = session, Position = new V { X = n.Position.X - Math.Sin(dir) * 1.8, Y = n.Position.Y - Math.Cos(dir) * 1.8, Z = n.Position.Z + 0.3 } }), r => r!.Code.ToString());
            await Task.Delay(800);
        }
        await Step($"Look entity {n.Ref.Id}", async () => await raw.Player.LookAsync(new LookRequest { Session = session, EntityId = n.Ref.Id }), r => $"{r!.Code} {Data(r)}");
        await Task.Delay(1500);
        await Keys("E");
        await Task.Delay(1500);
        await Shot(Path.Combine(outDir, "r4-1a-dialogo.png"));
        await Task.Delay(2500);
        await Shot(Path.Combine(outDir, "r4-1-dialogo.png"));
        await Keys("TAB");
        await Task.Delay(1500);
        await Keys("TAB");
        await Task.Delay(1500);
        await Keys("TAB");
        await Task.Delay(1500);
    }
    // location.changed: entra na Breezehome (interior) e volta.
    await Step("/coc WhiterunBreezehome", async () => await raw.Player.ChatAsync(new ChatRequest { Session = session, Message = "/coc BreezehomeOrigin" }), r => r!.Code.ToString());
    await Task.Delay(9000);
    var w = await Step("GetWorld (interior)", async () => await raw.World.GetWorldAsync(new GetWorldRequest { Session = session }), x => $"world={x!.World} interior={(x.Extra.TryGetValue("interior", out var i) ? Show(i) : "?")}");
    await Shot(Path.Combine(outDir, "r4-2-interior.png"));
    await Step("/coc WhiterunOrigin", async () => await raw.Player.ChatAsync(new ChatRequest { Session = session, Message = "/coc WhiterunOrigin" }), r => r!.Code.ToString());
    await Task.Delay(9000);
    DumpEvents("quest");
    DumpEvents("dialogue");
    DumpEvents("location");
}

async Task Comp()
{
    Directory.CreateDirectory(outDir);
    lock (events) events.Clear();
    var me = (await raw.Player.GetPlayersAsync(new GetPlayersRequest { Session = session })).Players[0];
    double yaw = me.Rotation.Yaw * Math.PI / 180;
    var c = await Step("SpawnCompanion", async () => await raw.Companion.SpawnCompanionAsync(new SpawnCompanionRequest { Session = session, Name = "Lucy", Position = new V { X = me.Position.X + Math.Sin(yaw) * 3, Y = me.Position.Y + Math.Cos(yaw) * 3, Z = me.Position.Z + 0.3 } }),
        e => $"{e!.Ref.Id} \"{e.Name}\" {e.Type} tags={string.Join("/", e.Tags)} pos={Fmt(e.Position)}");
    if (c is null) return;
    await Task.Delay(2000);
    await Shot(Path.Combine(outDir, "c-0-spawn.png"));
    await Step("ListCompanions", async () => await raw.Companion.ListCompanionsAsync(new ListCompanionsRequest { Session = session }), r => $"{r!.Companions.Count}: {string.Join(", ", r.Companions.Select(x => $"{x.Ref.Id} {x.Name} control={(x.Extra.TryGetValue("control", out var v) ? Show(v) : "?")}"))}");
    await Step("Control follow (jogador)", async () => await raw.Companion.ControlCompanionAsync(new ControlCompanionRequest { Session = session, CompanionId = c.Ref.Id, Follow = new CompanionFollow() }), r => $"{r!.Code} {r.Message} {Data(r)}");
    await Step("SetMovement forward 1 por 3 s", async () => await raw.Player.SetMovementAsync(new SetMovementRequest { Session = session, Forward = 1, DurationMs = 3000 }), r => r!.Code.ToString());
    await Task.Delay(6000);
    var me2 = (await raw.Player.GetPlayersAsync(new GetPlayersRequest { Session = session })).Players[0];
    var c2 = await raw.Npc.GetNpcAsync(new GetNpcRequest { Session = session, NpcId = c.Ref.Id });
    var dist = Math.Sqrt(Math.Pow(c2.Position.X - me2.Position.X, 2) + Math.Pow(c2.Position.Y - me2.Position.Y, 2));
    Check("seguiu (perto do jogador)", dist < 6, $"distância {dist:F1} m; companheira andou {Math.Sqrt(Math.Pow(c2.Position.X - c.Position.X, 2) + Math.Pow(c2.Position.Y - c.Position.Y, 2)):F1} m");
    await Shot(Path.Combine(outDir, "c-1-seguindo.png"));
    var target = new V { X = me2.Position.X + 6, Y = me2.Position.Y, Z = me2.Position.Z };
    await Step("Control moveTo +6 m em x", async () => await raw.Companion.ControlCompanionAsync(new ControlCompanionRequest { Session = session, CompanionId = c.Ref.Id, MoveTo = new CompanionMoveTo { Position = target, Speed = 2 } }), r => $"{r!.Code} {r.Message} {Data(r)}");
    for (int i = 0; i < 30; i++) { await Task.Delay(500); lock (events) if (events.Any(e => e.Type == "companion.action_finished")) break; }
    var c3 = await raw.Npc.GetNpcAsync(new GetNpcRequest { Session = session, NpcId = c.Ref.Id });
    var d3 = Math.Sqrt(Math.Pow(c3.Position.X - target.X, 2) + Math.Pow(c3.Position.Y - target.Y, 2));
    Check("chegou ao destino", d3 < 2.0, $"a {d3:F1} m do destino {Fmt(c3.Position)}");
    await Step("Control wait", async () => await raw.Companion.ControlCompanionAsync(new ControlCompanionRequest { Session = session, CompanionId = c.Ref.Id, Wait = new CompanionWait() }), r => $"{r!.Code} {r.Message} {Data(r)}");
    await Step("Control lookAt jogador", async () => await raw.Companion.ControlCompanionAsync(new ControlCompanionRequest { Session = session, CompanionId = c.Ref.Id, LookAt = new CompanionLookAt { EntityId = me2.Ref.Id } }), r => $"{r!.Code} {r.Message} {Data(r)}");
    await Step("Control say", async () => await raw.Companion.ControlCompanionAsync(new ControlCompanionRequest { Session = session, CompanionId = c.Ref.Id, Say = new CompanionSay { Text = "Oi! Eu sou a Lucy." } }), r => $"{r!.Code} {r.Message} {Data(r)}");
    await Task.Delay(500);
    await Shot(Path.Combine(outDir, "c-2-fala.png"));
    await Step("Control stop", async () => await raw.Companion.ControlCompanionAsync(new ControlCompanionRequest { Session = session, CompanionId = c.Ref.Id, Stop = new CompanionStop() }), r => $"{r!.Code} {r.Message} {Data(r)}");
    await Task.Delay(1000);
    DumpEvents("companion");
}

// ---- rodada 2 ----------------------------------------------------------------------------------------------------

async Task<EntityState> Me() => (await raw.Player.GetPlayersAsync(new GetPlayersRequest { Session = session })).Players[0];
async Task<EntityState> Npc(string id) => await raw.Npc.GetNpcAsync(new GetNpcRequest { Session = session, NpcId = id });
double Dist2D(V a, V b) => Math.Sqrt(Math.Pow(a.X - b.X, 2) + Math.Pow(a.Y - b.Y, 2));
V Ahead(EntityState me, double m, double dz = 0.3)
{
    // MB_E2E_YAW: rumo fixo (graus, 0 = norte, 90 = leste) no lugar do olhar do jogador, para apontar o roteiro para um
    // terreno aberto sem girar a câmera.
    var fixedYaw = Environment.GetEnvironmentVariable("MB_E2E_YAW");
    double yaw = (fixedYaw is not null ? double.Parse(fixedYaw, System.Globalization.CultureInfo.InvariantCulture) : me.Rotation.Yaw) * Math.PI / 180;
    return new V { X = me.Position.X + Math.Sin(yaw) * m, Y = me.Position.Y + Math.Cos(yaw) * m, Z = me.Position.Z + dz };
}
async Task<CommandReply?> Order(string name, string id, Action<ControlCompanionRequest> fill)
{
    var req = new ControlCompanionRequest { Session = session, CompanionId = id };
    fill(req);
    try
    {
        var r = await raw.Companion.ControlCompanionAsync(req);
        Console.WriteLine($"[{(r.Code == ResultCode.Ok ? "OK" : "FALHA")}] {name}: {r.Code} {r.Message} {Data(r)}");
        if (r.Code == ResultCode.Ok) pass++; else fail++;
        return r;
    }
    catch (RpcException e)
    {
        Console.WriteLine($"[rpc] {name}: {e.StatusCode} {e.Status.Detail}");
        return new CommandReply { Code = ResultCode.Error, Message = $"{e.StatusCode}: {e.Status.Detail}" };
    }
}
async Task<Event?> WaitEvent(string type, int ms, Func<Event, bool>? pred = null)
{
    var until = DateTime.UtcNow.AddMilliseconds(ms);
    while (DateTime.UtcNow < until)
    {
        lock (events) { var e = events.FirstOrDefault(x => x.Type == type && (pred is null || pred(x))); if (e is not null) return e; }
        await Task.Delay(250);
    }
    return null;
}
string Ev(Event? e) => e is null ? "(nenhum)" : $"{e.Type} src={e.Source?.Id} tgt={e.Target?.Id} {string.Join(" ", e.Data.Select(kv => $"{kv.Key}={Show(kv.Value)}"))}";
// O chat "/cmd" roda cada comando sozinho (sem referência selecionada; conferido em jogo: "prid" não vale para o
// comando seguinte). "prid X" fica guardado aqui e os comandos seguintes saem como "X.cmd".
async Task Console_(string cmd)
{
    if (cmd.StartsWith("prid ")) { ConsoleSel.Ref = cmd[5..].Trim(); Console.WriteLine($"   (console: ref {ConsoleSel.Ref})"); return; }
    string full = ConsoleSel.Ref is not null && !cmd.Contains('.') ? $"{ConsoleSel.Ref}.{cmd}" : cmd;
    await Step($"console {full}", async () => await raw.Player.ChatAsync(new ChatRequest { Session = session, Message = "/" + full }), r => $"{r!.Code} {r.Message}");
}
async Task<EntityState?> EnsureCompanion()
{
    var list = await raw.Companion.ListCompanionsAsync(new ListCompanionsRequest { Session = session });
    var me = await Me();
    if (list.Companions.Count > 0)
    {
        // Ficou longe (outra célula, depois de um coc): dispensa e chama de novo perto do jogador.
        if (Dist2D(list.Companions[0].Position, me.Position) < 30) return list.Companions[0];
        await raw.Companion.DespawnCompanionAsync(new DespawnCompanionRequest { Session = session, CompanionId = list.Companions[0].Ref.Id });
        await Task.Delay(1500);
    }
    return await Step("SpawnCompanion", async () => await raw.Companion.SpawnCompanionAsync(new SpawnCompanionRequest { Session = session, Name = "Lucy", Position = Ahead(me, 3) }),
        e => $"{e!.Ref.Id} \"{e.Name}\" pos={Fmt(e.Position)}");
}
// Jogador a m metros dela, do lado oposto ao alvo (veio, forja), olhando para ela: os dois no quadro.
async Task FrameWith(string companionId, V target, double m = 3.2)
{
    var cs = await Npc(companionId);
    double dx = cs.Position.X - target.X, dy = cs.Position.Y - target.Y, dl = Math.Max(0.1, Math.Sqrt(dx * dx + dy * dy));
    // MB_FRAME_ANGLE (graus): gira o ponto de vista em volta dela (outro NPC na frente, parede)
    double fa = double.Parse(Environment.GetEnvironmentVariable("MB_FRAME_ANGLE") ?? "0", System.Globalization.CultureInfo.InvariantCulture) * Math.PI / 180;
    (dx, dy) = (dx * Math.Cos(fa) - dy * Math.Sin(fa), dx * Math.Sin(fa) + dy * Math.Cos(fa));
    await raw.Player.TeleportAsync(new TeleportRequest { Session = session, Position = new V { X = cs.Position.X + dx / dl * m, Y = cs.Position.Y + dy / dl * m, Z = cs.Position.Z + 0.3 } });
    await Task.Delay(800);
    await raw.Player.LookAsync(new LookRequest { Session = session, EntityId = companionId, DurationMs = 0 });
    await Task.Delay(500);
}

async Task FaceEachOther(string companionId, double m = 2.2)
{
    // Jogador na frente dela, olhando para ela; ela olhando para o jogador (prints de frente).
    var c = await Npc(companionId);
    double yaw = c.Rotation.Yaw * Math.PI / 180;
    var spot = new V { X = c.Position.X + Math.Sin(yaw) * m, Y = c.Position.Y + Math.Cos(yaw) * m, Z = c.Position.Z + 0.3 };
    await raw.Player.TeleportAsync(new TeleportRequest { Session = session, Position = spot });
    await Task.Delay(600);
    await raw.Player.LookAsync(new LookRequest { Session = session, EntityId = companionId, DurationMs = 0 });
    var me = await Me();
    await Order("lookAt jogador", companionId, r => r.LookAt = new CompanionLookAt { EntityId = me.Ref.Id });
    await Task.Delay(1200);
}

// move_to (andando e correndo), wait parado e sandbox, follow e stop.
async Task Comp2()
{
    Directory.CreateDirectory(outDir);
    lock (events) events.Clear();
    var c = await EnsureCompanion();
    if (c is null) return;
    var id = c.Ref.Id;
    await Order("stop", id, r => r.Stop = new CompanionStop());
    // Destinos no chão: posições por onde o jogador andou (o marcador vai na posição exata; fora da navmesh ela não chega).
    var p0 = (await Me()).Position;
    await raw.Player.SetMovementAsync(new SetMovementRequest { Session = session, Forward = 1, DurationMs = 3000 });
    await Task.Delay(3600);
    var p1 = (await Me()).Position;
    // Sai do caminho dela (parado no destino ou no meio, o jogador atrapalha a chegada): volta até p0, atrás dela.
    await raw.Player.SetMovementAsync(new SetMovementRequest { Session = session, Forward = -1, DurationMs = 3000 });
    await Task.Delay(3600);
    var pm = new V { X = (p0.X + p1.X) / 2, Y = (p0.Y + p1.Y) / 2, Z = (p0.Z + p1.Z) / 2 };
    Console.WriteLine($"   destinos: p0={Fmt(p0)} p1={Fmt(p1)} ({Dist2D(p0, p1):F1} m)");
    foreach (var (label, speed, target) in new[] { ("andando", 1.0, p1), ("correndo", 2.0, pm) })
    {
        lock (events) events.RemoveAll(e => e.Type == "companion.action_finished");
        var start = await Npc(id);
        var t0 = DateTime.UtcNow;
        await Order($"moveTo {Fmt(target)} ({label}, {Dist2D(start.Position, target):F1} m)", id, r => r.MoveTo = new CompanionMoveTo { Position = target, Speed = speed });
        var fin = await WaitEvent("companion.action_finished", 90000, e => e.Data.TryGetValue("action", out var a) && a.StringValue == "move_to");
        var end = await Npc(id);
        Console.WriteLine($"   fim: {Ev(fin)} em {(DateTime.UtcNow - t0).TotalSeconds:F1} s");
        Check($"move_to {label}: chegou (< 2 m) e action_finished success", fin is not null && fin.Data["success"].BoolValue && Dist2D(end.Position, target) < 2.0,
            $"a {Dist2D(end.Position, target):F1} m do destino; andou {Dist2D(end.Position, start.Position):F1} m");
    }
    // Destino inalcançável (20 m acima do chão): o prazo encerra a ordem com timeout.
    {
        lock (events) events.RemoveAll(e => e.Type == "companion.action_finished");
        var here = (await Npc(id)).Position;
        var air = new V { X = here.X + 3, Y = here.Y, Z = here.Z + 20 };
        var t0 = DateTime.UtcNow;
        await Order("moveTo no ar (inalcançável)", id, r => r.MoveTo = new CompanionMoveTo { Position = air, Speed = 1 });
        var fin = await WaitEvent("companion.action_finished", 60000, e => e.Data.TryGetValue("action", out var a) && a.StringValue == "move_to");
        Console.WriteLine($"   fim: {Ev(fin)} em {(DateTime.UtcNow - t0).TotalSeconds:F1} s");
        Check("move_to inalcançável termina (timeout/unreachable)", fin is not null && !fin.Data["success"].BoolValue);
    }
    var me = await Me();
    await Shot(Path.Combine(outDir, "c2-0-move-to.png"));

    // wait parado: o jogador se afasta 10 m e ela não sai do lugar.
    var w = await Order("wait (parado)", id, r => r.Wait = new CompanionWait());
    Check("wait: data.mode = stay", w is not null && w.Data.TryGetValue("mode", out var m1) && m1.StringValue == "stay");
    var before = await Npc(id);
    me = await Me();
    await raw.Player.TeleportAsync(new TeleportRequest { Session = session, Position = new V { X = me.Position.X, Y = me.Position.Y + 10, Z = me.Position.Z + 0.5 } });
    await Task.Delay(8000);
    var after = await Npc(id);
    Check("wait: ficou parada com o jogador a 10 m", Dist2D(before.Position, after.Position) < 1.0, $"moveu {Dist2D(before.Position, after.Position):F2} m; goal={after.Goals.FirstOrDefault()?.Name}");

    // wait sandbox: passeia no raio (anda alguma coisa em 25 s, sem sair de ~7 m).
    var ws = await Order("wait sandbox 7 m", id, r => r.Wait = new CompanionWait { Sandbox = true, RadiusM = 7 });
    Check("wait sandbox: data.mode = sandbox", ws is not null && ws.Data.TryGetValue("mode", out var m2) && m2.StringValue == "sandbox");
    var maxD = 0.0; var moved = 0.0; var last = after.Position;
    for (int i = 0; i < 25; i++)
    {
        await Task.Delay(1000);
        var n = await Npc(id);
        maxD = Math.Max(maxD, Dist2D(n.Position, after.Position)); moved += Dist2D(n.Position, last); last = n.Position;
        if (i == 0) Console.WriteLine($"   goal no sandbox: {n.Goals.FirstOrDefault()?.Name}");
    }
    Check("wait sandbox: passeou sem sair do raio", moved > 0.5 && maxD < 12, $"percorreu {moved:F1} m, afastou no máximo {maxD:F1} m");
    await Shot(Path.Combine(outDir, "c2-1-sandbox.png"));
    await Order("follow", id, r => r.Follow = new CompanionFollow());
    // Até 15 s para voltar (do sandbox ela pode estar a mais de 15 m).
    var f = await Npc(id);
    for (int i = 0; i < 15; i++)
    {
        await Task.Delay(1000);
        me = await Me();
        f = await Npc(id);
        if (Dist2D(f.Position, me.Position) < 8) break;
    }
    Check("follow depois do wait: voltou para perto", Dist2D(f.Position, me.Position) < 8, $"{Dist2D(f.Position, me.Position):F1} m");
    DumpEvents("companion");
}

// Regra de controle (§22.5): diálogo com ela e sangramento → released / UNAVAILABLE / restored. Perdida (lost).
async Task Ctl()
{
    Directory.CreateDirectory(outDir);
    lock (events) events.Clear();
    var c = await EnsureCompanion();
    if (c is null) return;
    var id = c.Ref.Id;
    await Order("follow", id, r => r.Follow = new CompanionFollow());
    await FaceEachOther(id);
    // Diálogo: o jogador "ativa" a companheira pelo console (mesmo efeito do E).
    await Console_($"prid {id.Replace("0x", "")}");
    await Console_("activate player");
    var rel = await WaitEvent("companion.control_released", 6000);
    Console.WriteLine($"   {Ev(rel)}");
    Check("diálogo → control_released (dialogue)", rel is not null && rel.Data["cause"].StringValue == "dialogue");
    await Shot(Path.Combine(outDir, "ctl-0-dialogo.png"));
    var refused = await Order("ordem durante o diálogo (espera UNAVAILABLE)", id, r => r.Stop = new CompanionStop());
    Check("ordem recusada com UNAVAILABLE", refused is not null && (refused.Code == ResultCode.Unavailable || refused.Message.Contains("Unavailable") || refused.Message.Contains("controlando")), refused?.Message ?? "");
    var list = await raw.Companion.ListCompanionsAsync(new ListCompanionsRequest { Session = session });
    var ex = list.Companions[0].Extra;
    Check("ListCompanions: extra.control = game", ex.TryGetValue("control", out var ctl) && ctl.StringValue == "game", $"cause={(ex.TryGetValue("control_cause", out var cc) ? cc.StringValue : "-")}");
    if (rel is not null) { await Keys("ESCAPE"); await Task.Delay(1500); }  // sem diálogo aberto, ESC abriria o menu
    var res = await WaitEvent("companion.control_restored", 6000, e => e.Data["cause"].StringValue == "dialogue");
    Console.WriteLine($"   {Ev(res)}");
    Check("fim do diálogo → control_restored (dialogue)", res is not null);
    await Order("ordem depois do diálogo (aceita)", id, r => r.Follow = new CompanionFollow());

    // Sangramento: dano letal (ela é essencial) → downed + released(downed); levanta → recovered + restored.
    lock (events) events.Clear();
    await Console_($"prid {id.Replace("0x", "")}");
    await Console_("damageav health 2000");
    var down = await WaitEvent("companion.downed", 8000);
    var relD = await WaitEvent("companion.control_released", 2000, e => e.Data["cause"].StringValue == "downed");
    Console.WriteLine($"   {Ev(down)}\n   {Ev(relD)}");
    Check("companion.downed + control_released(downed)", down is not null && relD is not null);
    await Task.Delay(1500);
    await Shot(Path.Combine(outDir, "ctl-1-caida.png"));
    var refused2 = await Order("ordem caída (espera UNAVAILABLE)", id, r => r.Follow = new CompanionFollow());
    Check("ordem recusada caída", refused2 is not null && refused2.Code != ResultCode.Ok);
    await Console_("restoreav health 2000");
    var rec = await WaitEvent("companion.recovered", 40000);
    var resD = await WaitEvent("companion.control_restored", 3000, e => e.Data["cause"].StringValue == "downed");
    Console.WriteLine($"   {Ev(rec)}\n   {Ev(resD)}");
    Check("companion.recovered + control_restored(downed)", rec is not null && resD is not null);

    // Perdida: wait e o jogador vai 80 m para longe → lost(far).
    lock (events) events.Clear();
    await Order("wait", id, r => r.Wait = new CompanionWait());
    var me = await Me();
    await raw.Player.TeleportAsync(new TeleportRequest { Session = session, Position = new V { X = me.Position.X + 80, Y = me.Position.Y, Z = me.Position.Z + 20 } });
    var lost = await WaitEvent("companion.lost", 8000);
    Console.WriteLine($"   {Ev(lost)}");
    Check("companion.lost (far)", lost is not null && lost.Data["reason"].StringValue == "far");
    await raw.Player.TeleportAsync(new TeleportRequest { Session = session, Position = me.Position });
    await Task.Delay(2000);
    await Order("follow", id, r => r.Follow = new CompanionFollow());
    DumpEvents("companion");
}

// Combate de teste: lobo perto do jogador; target_changed, damaged, died; ataque do jogador e da companheira.
async Task Combat()
{
    Directory.CreateDirectory(outDir);
    lock (events) events.Clear();
    await Console_("player.additem 00012EB7 1");          // espada de ferro
    await Console_("player.equipitem 00012EB7");
    await Task.Delay(800);
    var me = await Me();
    var wolf = await Step("SpawnEntity lobo (Skyrim.esm|0x023ABE)", async () => await raw.World.SpawnEntityAsync(new SpawnEntityRequest { Session = session, Type = "Skyrim.esm|0x023ABE", Position = Ahead(me, 6) }),
        e => $"{e!.Ref.Id} \"{e.Name}\" {e.Type}");
    if (wolf is null) return;
    var tc = await WaitEvent("entity.target_changed", 10000, e => e.Source?.Id == wolf.Ref.Id);
    Console.WriteLine($"   {Ev(tc)}");
    Check("entity.target_changed (o lobo mira o jogador)", tc is not null && tc.Target?.Id == me.Ref.Id);
    var c = await EnsureCompanion();
    if (c is not null) await Order("companheira: attack lobo", c.Ref.Id, r => r.Attack = new CompanionAttack { TargetId = wolf.Ref.Id });
    // O jogador mira e ataca algumas vezes.
    for (int i = 0; i < 6; i++)
    {
        await raw.Player.LookAsync(new LookRequest { Session = session, EntityId = wolf.Ref.Id, DurationMs = 0 });
        await raw.Player.AttackAsync(new AttackRequest { Session = session });
        await Task.Delay(900);
        if (i == 1) await Shot(Path.Combine(outDir, "cb-0-ataque.png"));
        lock (events) if (events.Any(e => e.Type == "entity.died")) break;
    }
    var dmg = await WaitEvent("entity.damaged", 3000, e => e.Target?.Id == wolf.Ref.Id || e.Source?.Id == wolf.Ref.Id);
    Console.WriteLine($"   {Ev(dmg)}");
    Check("entity.damaged (lobo)", dmg is not null);
    var died = await WaitEvent("entity.died", 30000, e => e.Source?.Id == wolf.Ref.Id || e.Target?.Id == wolf.Ref.Id);
    Console.WriteLine($"   {Ev(died)}");
    Check("entity.died (lobo)", died is not null);
    await Shot(Path.Combine(outDir, "cb-1-morto.png"));
    // use_item: bloquear (mão esquerda) segurando 1,5 s.
    await Step("UseItem off 1500 ms (bloquear)", async () => await raw.Player.UseItemAsync(new UseItemRequest { Session = session, Hand = "off", HoldMs = 1500 }), r => $"{r!.Code} {Data(r)}");
    await Task.Delay(700);
    await Shot(Path.Combine(outDir, "cb-2-bloqueio.png"));
    await Task.Delay(1500);
    // npc.animation: um NPC perto acena (print de frente).
    var npcs = await raw.Npc.ListNpcsAsync(new ListNpcsRequest { Session = session, RadiusM = 30, Limit = 5 });
    var n = npcs.Npcs.FirstOrDefault(x => x.Health > 0 && !x.Tags.Contains("companion"));
    if (n is not null)
    {
        await raw.Player.LookAsync(new LookRequest { Session = session, EntityId = n.Ref.Id, DurationMs = 0 });
        await Step($"PlayAnimation IdleWave em {n.Ref.Id} \"{n.Name}\"", async () => await raw.Npc.PlayAnimationAsync(new PlayAnimationRequest { Session = session, NpcId = n.Ref.Id, Animation = "IdleWave" }), r => $"{r!.Code} {r.Message}");
        await Task.Delay(900);
        await Shot(Path.Combine(outDir, "cb-3-aceno.png"));
    }
    DumpEvents("entity");
}

// Aparência: cada avatar de params.avatars (o ESP decide a lista) com print de frente, depois o padrão.
async Task Avatars()
{
    Directory.CreateDirectory(outDir);
    var caps = await raw.Session.GetCapabilitiesAsync(new GetCapabilitiesRequest { Session = session });
    var cap = caps.Capabilities.FirstOrDefault(x => x.Name == "companion.appearance");
    var names = cap is not null && cap.Params.TryGetValue("avatars", out var v) ? v.ListValue.Values.Select(x => x.StringValue).ToList() : new List<string>();
    Console.WriteLine($"   avatares declarados: {string.Join(", ", names)}");
    Check("companion.appearance declarada com avatares", names.Count > 0);
    // Spawn com variant = avatar (lucy, se houver): dispensa a atual e chama de novo.
    var list = await raw.Companion.ListCompanionsAsync(new ListCompanionsRequest { Session = session });
    foreach (var old in list.Companions)
        await raw.Companion.DespawnCompanionAsync(new DespawnCompanionRequest { Session = session, CompanionId = old.Ref.Id });
    await Task.Delay(1500);
    var me0 = await Me();
    string first = names.Contains("lucy") ? "lucy" : names.FirstOrDefault() ?? "";
    var c = await Step($"SpawnCompanion variant={first}", async () => await raw.Companion.SpawnCompanionAsync(new SpawnCompanionRequest { Session = session, Name = "Lucy", Position = Ahead(me0, 3), Variant = first }),
        e => $"{e!.Ref.Id} \"{e.Name}\"");
    if (c is null) return;
    var id = c.Ref.Id;
    await Task.Delay(2500);
    await Order("wait", id, r => r.Wait = new CompanionWait());
    await FaceEachOther(id);
    await Shot(Path.Combine(outDir, $"av-spawn-{first}.png"));
    var bad0 = await Step("SpawnCompanion variant inexistente (espera unknown_avatar)", async () => await raw.Companion.SpawnCompanionAsync(new SpawnCompanionRequest { Session = session, Name = "Lucy", Variant = "nao_existe" }), e => e!.Ref.Id);
    Check("spawn com variant desconhecido recusado", bad0 is null);

    async Task Poses(string name)
    {
        await FaceEachOther(id);
        await Shot(Path.Combine(outDir, $"av-{name}-frente.png"));
        // De lado: jogador a 2,5 m à direita dela.
        var n = await Npc(id);
        double yaw = (n.Rotation.Yaw + 90) * Math.PI / 180;
        await raw.Player.TeleportAsync(new TeleportRequest { Session = session, Position = new V { X = n.Position.X + Math.Sin(yaw) * 2.5, Y = n.Position.Y + Math.Cos(yaw) * 2.5, Z = n.Position.Z + 0.3 } });
        await Task.Delay(600);
        await raw.Player.LookAsync(new LookRequest { Session = session, EntityId = id, DurationMs = 0 });
        await Task.Delay(400);
        await Shot(Path.Combine(outDir, $"av-{name}-lado.png"));
        // Andando e correndo: segue o jogador, que se afasta 7 m (anda) e depois 25 m (corre); print com ela vindo.
        foreach (var (pose, dist, wait) in new[] { ("andando", 7.0, 900), ("correndo", 25.0, 1600) })
        {
            n = await Npc(id);
            double y2 = n.Rotation.Yaw * Math.PI / 180;
            await raw.Player.TeleportAsync(new TeleportRequest { Session = session, Position = new V { X = n.Position.X + Math.Sin(y2) * dist, Y = n.Position.Y + Math.Cos(y2) * dist, Z = n.Position.Z + 0.5 } });
            await Task.Delay(300);
            await Order("follow", id, r => r.Follow = new CompanionFollow());
            await raw.Player.LookAsync(new LookRequest { Session = session, EntityId = id, DurationMs = 0 });
            await Task.Delay(wait);
            await raw.Player.LookAsync(new LookRequest { Session = session, EntityId = id, DurationMs = 0 });
            await Shot(Path.Combine(outDir, $"av-{name}-{pose}.png"));
            await Task.Delay(4000);
            await Order("wait", id, r => r.Wait = new CompanionWait());
        }
    }
    foreach (var name in names)
    {
        var r = await Order($"appearance {name}", id, q => q.Appearance = new CompanionAppearance { Avatar = name });
        Check($"appearance {name}: data.avatar", r is not null && r.Data.TryGetValue("avatar", out var a) && a.StringValue == name);
        await Task.Delay(2500);
        await Poses(name);
    }
    var bad = await Order("appearance inexistente (espera unknown_avatar)", id, q => q.Appearance = new CompanionAppearance { Avatar = "nao_existe" });
    Check("unknown_avatar", bad is not null && bad.Message.Contains("unknown_avatar"));
    var def = await Order("appearance \"default\" (volta ao padrão)", id, q => q.Appearance = new CompanionAppearance { Avatar = "default" });
    Check("default aceito", def is not null && def.Code == ResultCode.Ok);
    await Task.Delay(2500);
    await FaceEachOther(id);
    await Shot(Path.Combine(outDir, "av-default.png"));
    if (args.Length > 2 && args[2] == "keep" && names.Contains("kael"))   // deixa kael (para salvar/carregar)
    {
        await Order("appearance kael (keep)", id, q => q.Appearance = new CompanionAppearance { Avatar = "kael" });
        await Task.Delay(2500);
        await FaceEachOther(id);
        await Shot(Path.Combine(outDir, "av-kael-antes-de-salvar.png"));
    }
}

// select_slot e swap_hands.
async Task Hands()
{
    await Console_("player.additem 00012EB7 1");   // espada de ferro
    await Console_("player.additem 0001397E 1");   // adaga de ferro
    await Console_("player.equipitem 00012EB7 0 right");
    await Console_("player.equipitem 0001397E 0 left");
    await Task.Delay(1000);
    var inv = await raw.Player.GetInventoryAsync(new GetInventoryRequest { Session = session });
    Console.WriteLine($"   antes: main={inv.MainHand?.Id} {inv.MainHand?.Name} off={inv.OffHand?.Id} {inv.OffHand?.Name}");
    var sw = await Step("SwapHands", async () => await raw.Player.SwapHandsAsync(new SwapHandsRequest { Session = session }), r => $"{r!.Code} {r.Message} {Data(r)}");
    await Task.Delay(1000);
    var inv2 = await raw.Player.GetInventoryAsync(new GetInventoryRequest { Session = session });
    Console.WriteLine($"   depois: main={inv2.MainHand?.Id} {inv2.MainHand?.Name} off={inv2.OffHand?.Id} {inv2.OffHand?.Name}");
    Check("swap_hands trocou as mãos", inv.MainHand?.Id == inv2.OffHand?.Id && inv.OffHand?.Id == inv2.MainHand?.Id);
    if (outDir != ".") await Shot(Path.Combine(outDir, "h-0-trocou.png"));
    for (int s = 0; s < 8; s++)
        await Step($"SelectSlot {s}", async () => await raw.Player.SelectSlotAsync(new SelectSlotRequest { Session = session, Slot = s }), r => $"{r!.Code} {r.Message} {Data(r)}");
}

// interact: alvo pela mira do jogador (extra.crosshair_target) ou por id (args[2]).
async Task Interact()
{
    Directory.CreateDirectory(outDir);
    lock (events) events.Clear();
    var c = await EnsureCompanion();
    if (c is null) return;
    var me = await Me();
    var target = args.Length > 2 ? args[2] : (me.Extra.TryGetValue("crosshair_target", out var ct) ? ct.StringValue : "");
    Console.WriteLine($"   alvo: {target}");
    var r = await Order($"interact {target}", c.Ref.Id, q => q.Interact = new CompanionInteract { EntityId = target });
    var fin = await WaitEvent("companion.action_finished", 60000, e => e.Data.TryGetValue("action", out var a) && a.StringValue == "interact");
    Console.WriteLine($"   {Ev(fin)}");
    Check("interact terminou com sucesso", fin is not null && fin.Data["success"].BoolValue);
    await Task.Delay(1000);
    await Shot(Path.Combine(outDir, $"i-{target}.png"));
}

// ---- rodada 3 (complemento do 1.9: objetos, itens obtidos, estação, unlock/light_torch) ---------------------------

async Task<ObjectsResponse?> ListObjects(double radius = 24, params string[] kinds)
{
    var req = new GetObjectsRequest { Session = session, RadiusM = radius, Limit = 64 };
    req.Kinds.AddRange(kinds);
    return await Step($"GetObjects {radius} m [{string.Join(",", kinds)}]", async () => await raw.World.GetObjectsAsync(req),
        r => $"{r!.Objects.Count} objetos (truncated={r.Truncated}): " + string.Join("; ", r.Objects.Take(12).Select(o =>
            $"{o.Id} {o.Kind} \"{o.Name}\" d={o.DistanceM:F1} state={o.State} locked={o.Locked}/{o.LockLevel} base={o.Base} [{string.Join(" ", o.Extra.Select(kv => $"{kv.Key}={Show(kv.Value)}"))}]")));
}
async Task<Event?> PlayerActivate(string id)
{
    lock (events) events.RemoveAll(e => e.Type == "player.task_finished");
    await Step($"Player.Task activate {id}", async () => await raw.Player.TaskAsync(new PlayerTaskRequest { Session = session, Activate = new PlayerActivate { EntityId = id } }), r => $"{r!.Code} {Data(r)}");
    var fin = await WaitEvent("player.task_finished", 5000);
    Console.WriteLine($"   {Ev(fin)}");
    return fin;
}
async Task<Event?> CompanionInteract(string companionId, string id)
{
    lock (events) events.RemoveAll(e => e.Type == "companion.action_finished");
    await Order($"interact {id}", companionId, q => q.Interact = new CompanionInteract { EntityId = id });
    var fin = await WaitEvent("companion.action_finished", 60000, e => e.Data.TryGetValue("action", out var a) && a.StringValue == "interact");
    Console.WriteLine($"   {Ev(fin)}");
    return fin;
}
bool HasItems(Event? e) => e is not null && e.Data.TryGetValue("items", out var v) && v.ListValue.Values.Count > 0;

// Lista tudo por perto (Whiterun: portas, baús, forja da Adrianne, curtume, alquimia) e cada kind pedido sozinho.
async Task Objects()
{
    var all = await ListObjects(32);
    Check("get_objects devolve objetos com kind e base", all is not null && all.Objects.Count > 0 && all.Objects.All(o => o.Kind != "" && o.Base.Contains('|')));
    var st = await ListObjects(48, "station");
    Check("estações com extra.station", st is not null && st.Objects.All(o => o.Extra.ContainsKey("station")));
    var doors = await ListObjects(48, "door");
    Check("filtro por kind (só portas)", doors is not null && doors.Objects.All(o => o.Kind == "door"));
}

// Saque: spawn de um baú perto, o jogador ativa (itens no player.task_finished); um lobo morto, a companheira saqueia.
async Task Loot()
{
    lock (events) events.Clear();
    var me = await Me();
    var chest = await Step("Spawn baú (TreasBanditChest, ou args[2])", async () => await raw.World.SpawnEntityAsync(new SpawnEntityRequest { Session = session, Type = args.Length > 2 ? args[2] : "Skyrim.esm|0x03AC21", Position = Ahead(me, 1.5, 0) }), e => $"{e!.Ref.Id} {e.Name}");
    if (chest is not null)
    {
        var fin = await PlayerActivate(chest.Ref.Id);
        Check("activate no baú: success com items", fin is not null && fin.Data["success"].BoolValue && fin.Data.ContainsKey("items"));
    }
    var c = await EnsureCompanion();
    var wolf = await Step("Spawn lobo", async () => await raw.World.SpawnEntityAsync(new SpawnEntityRequest { Session = session, Type = "Skyrim.esm|0x023ABE", Position = Ahead(me, 4) }), e => $"{e!.Ref.Id}");
    if (wolf is not null && c is not null)
    {
        await Console_($"prid {wolf.Ref.Id.Replace("0x", "")}");
        await Console_("kill");
        await Task.Delay(1500);
        var fin = await CompanionInteract(c.Ref.Id, wolf.Ref.Id);
        Check("companheira saqueia o corpo (kind corpse, items)", fin is not null && fin.Data["success"].BoolValue && fin.Data["kind"].StringValue == "corpse" && HasItems(fin));
    }
}

// Mineração: veio mais perto (rode numa mina: /coc em uma mina, ex. "coc LeftHandMine"); sem picareta → missing_tool.
async Task Mine()
{
    lock (events) events.Clear();
    var veins = await ListObjects(48, "ore_vein");
    var v = veins?.Objects.FirstOrDefault();
    if (v is null) { Check("há veio por perto", false); return; }
    var c = await EnsureCompanion();
    if (c is null) return;
    await Console_($"prid {c.Ref.Id.Replace("0x", "")}");
    await Console_("removeitem 000E3C16 10");   // tira a picareta (Pickaxe)
    var fail = await CompanionInteract(c.Ref.Id, v.Id);
    Check("sem picareta: missing_tool needed=pickaxe", fail is not null && fail.Data["reason"].StringValue == "missing_tool" && fail.Data["needed"].StringValue == "pickaxe");
    await Console_($"prid {c.Ref.Id.Replace("0x", "")}");
    await Console_("additem 000E3C16 1");
    var ok = await CompanionInteract(c.Ref.Id, v.Id);
    Check("com picareta: success e items = minério", ok is not null && ok.Data["success"].BoolValue && HasItems(ok));
    // Prova: ela no veio (o print mostra a companheira ao lado do veio; d = distância dela ao veio).
    Directory.CreateDirectory(outDir);
    var cn = await Npc(c.Ref.Id);
    Check("ela foi até o veio (≤ 3 m)", Dist2D(cn.Position, v.Position) <= 3.0, $"d={Dist2D(cn.Position, v.Position):F1} m");
    await FrameWith(c.Ref.Id, v.Position);
    await Shot(Path.Combine(outDir, "m-0-veio.png"));
    await Console_("player.additem 000E3C16 1");
    var me = await Me();
    await raw.Player.TeleportAsync(new TeleportRequest { Session = session, Position = new V { X = v.Position.X - 1.2, Y = v.Position.Y, Z = v.Position.Z + 0.3 } });
    await Task.Delay(1000);
    var pf = await PlayerActivate(v.Id);
    Check("jogador minera o veio (activate): items", pf is not null && HasItems(pf));
}

// Fabricar: adaga de ferro (Skyrim.esm|0x01397E) na forja (perto da Warmaiden's em Whiterun).
async Task Craft()
{
    lock (events) events.Clear();
    var item = args.Length > 2 ? args[2] : "Skyrim.esm|0x01397E";
    await Console_("player.additem 0005ACE4 2");   // lingote de ferro
    await Console_("player.additem 000800E4 2");   // tira de couro
    var bad = await Step("Player craft na estação errada (tanning)", async () => await raw.Player.TaskAsync(new PlayerTaskRequest { Session = session, Craft = new CompanionCraft { Item = item, Count = 1, Station = "tanning" } }), r => $"{r!.Code} {Data(r)}");
    Check("estação que não serve → no_station", bad is not null && bad.Data["reason"].StringValue == "no_station");
    var ok = await Step("Player craft (estação vazia = a mais perto)", async () => await raw.Player.TaskAsync(new PlayerTaskRequest { Session = session, Craft = new CompanionCraft { Item = item, Count = 1 } }), r => $"{r!.Code} {Data(r)}");
    Check("craft com sucesso traz station", ok is not null && ok.Data["success"].BoolValue && ok.Data["station"].StringValue == "forge");
    var c = await EnsureCompanion();
    if (c is null) return;
    await Console_($"prid {c.Ref.Id.Replace("0x", "")}");
    await Console_("additem 0005ACE4 1");
    await Console_("additem 000800E4 1");
    lock (events) events.RemoveAll(e => e.Type == "companion.action_finished");
    // Ela anda até a forja (até 64 m; GoTo do Papyrus) e fabrica lá: o print mostra ela na forja.
    await Order("companheira craft forge", c.Ref.Id, q => q.Craft = new CompanionCraft { Item = item, Count = 1, Station = "forge" });
    var fin = await WaitEvent("companion.action_finished", 130000, e => e.Data["action"].StringValue == "craft");
    Console.WriteLine($"   {Ev(fin)}");
    Check("companheira fabricou (crafted, station, station_id)", fin is not null && fin.Data["success"].BoolValue && fin.Data.ContainsKey("station_id"));
    if (fin is not null && fin.Data.TryGetValue("station_id", out var sid))
    {
        var forge = (await raw.World.GetObjectsAsync(new GetObjectsRequest { Session = session, RadiusM = 64, Limit = 256 })).Objects.FirstOrDefault(o => o.Id == sid.StringValue);
        var cn = await Npc(c.Ref.Id);
        if (forge is not null) Check("ela está na forja (≤ 3 m)", Dist2D(cn.Position, forge.Position) <= 3.0, $"d={Dist2D(cn.Position, forge.Position):F1} m");
        Directory.CreateDirectory(outDir);
        if (forge is not null) await FrameWith(c.Ref.Id, forge.Position);
        else await raw.Player.LookAsync(new LookRequest { Session = session, EntityId = c.Ref.Id, DurationMs = 0 });
        await Task.Delay(600);
        await Shot(Path.Combine(outDir, "cr-1-na-forja.png"));
    }
}

// unlock: porta/baú trancado (args[2] = RefID; senão o primeiro trancado por perto). Sem gazua → no_lockpick.
async Task Unlock()
{
    lock (events) events.Clear();
    var c = await EnsureCompanion();
    if (c is null) return;
    var target = args.Length > 2 ? args[2] : (await ListObjects(48, "door", "container"))?.Objects.FirstOrDefault(o => o.Locked && o.LockLevel != "key")?.Id;
    if (target is null) { Check("há algo trancado por perto", false); return; }
    async Task<Event?> Use(string ability, string t)
    {
        lock (events) events.RemoveAll(e => e.Type == "companion.action_finished");
        await Order($"use_ability {ability} {t}", c.Ref.Id, q => q.UseAbility = new CompanionUseAbility { Ability = ability, TargetId = t });
        var fin = await WaitEvent("companion.action_finished", 60000, e => e.Data["action"].StringValue == "use_ability");
        Console.WriteLine($"   {Ev(fin)}");
        return fin;
    }
    await Console_($"prid {c.Ref.Id.Replace("0x", "")}");
    await Console_("removeitem 0000000A 100");
    var nl = await Use("unlock", target);
    Check("sem gazua → no_lockpick", nl is not null && nl.Data["reason"].StringValue == "no_lockpick");
    await Console_($"prid {c.Ref.Id.Replace("0x", "")}");
    await Console_("additem 0000000A 5");
    await Console_("forceav lockpicking 100");
    var ok = await Use("unlock", target);
    Check("unlock: locked=false, lock_level", ok is not null && ok.Data["success"].BoolValue && !ok.Data["locked"].BoolValue);
    var again = await Use("unlock", target);
    Check("de novo → not_locked", again is not null && again.Data["reason"].StringValue == "not_locked");
}

// light_torch: sem alvo, sem tocha → no_torch; com tocha → state lit.
async Task Torch()
{
    lock (events) events.Clear();
    var c = await EnsureCompanion();
    if (c is null) return;
    async Task<Event?> Use()
    {
        lock (events) events.RemoveAll(e => e.Type == "companion.action_finished");
        await Order("use_ability light_torch", c.Ref.Id, q => q.UseAbility = new CompanionUseAbility { Ability = "light_torch" });
        var fin = await WaitEvent("companion.action_finished", 5000, e => e.Data["action"].StringValue == "use_ability");
        Console.WriteLine($"   {Ev(fin)}");
        return fin;
    }
    await Console_($"prid {c.Ref.Id.Replace("0x", "")}");
    await Console_("removeitem 0001D4EC 100");
    var no = await Use();
    Check("sem tocha → no_torch", no is not null && no.Data["reason"].StringValue == "no_torch");
    await Console_($"prid {c.Ref.Id.Replace("0x", "")}");
    await Console_("additem 0001D4EC 1");
    var ok = await Use();
    Check("com tocha → state lit", ok is not null && ok.Data["success"].BoolValue && ok.Data["state"].StringValue == "lit");
    await FaceEachOther(c.Ref.Id);
    await Shot(Path.Combine(outDir, "t-0-tocha.png"));
}

// ---- rodada final: move_to (pacote de viagem), interact longe, tecido, Kael masculino -------------------------------

// Linhas do log do plugin (Documentos\My Games\Skyrim Special Edition\SKSE\ModBridge.log) com o trecho dado, as últimas n.
List<string> PluginLog(string contains, int n = 8)
{
    var path = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.MyDocuments), "My Games", "Skyrim Special Edition", "SKSE", "ModBridge.log");
    try
    {
        using var fs = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
        using var sr = new StreamReader(fs);
        var lines = sr.ReadToEnd().Split('\n').Where(l => l.Contains(contains)).Select(l => l.TrimEnd('\r')).ToList();
        return lines.TakeLast(n).ToList();
    }
    catch (Exception e) { return [$"(log ilegível: {e.Message})"]; }
}

// Uma ordem move_to e o fim dela; prints no meio do caminho (a cada 4 s, até 3) e na chegada.
async Task<(Event? fin, double secs)> MoveAndWait(string companionId, V target, bool run, string shotPrefix, int timeoutMs = 140000)
{
    lock (events) events.RemoveAll(e => e.Type == "companion.action_finished");
    var t0 = DateTime.UtcNow;
    await Order($"move_to {Fmt(target)} {(run ? "correndo" : "andando")}", companionId, q => q.MoveTo = new CompanionMoveTo { Position = target, Speed = run ? 2 : 1 });
    Event? fin = null;
    for (int i = 0; fin is null && (DateTime.UtcNow - t0).TotalMilliseconds < timeoutMs; i++)
    {
        fin = await WaitEvent("companion.action_finished", 4000, e => e.Data["action"].StringValue == "move_to");
        if (fin is null && i < 3)
        {
            var c = await Npc(companionId);
            Console.WriteLine($"   {i * 4 + 4} s: ela em {Fmt(c.Position)}, falta {Dist2D(c.Position, target):F1} m");
            await raw.Player.LookAsync(new LookRequest { Session = session, EntityId = companionId, DurationMs = 0 });
            await Shot(Path.Combine(outDir, $"{shotPrefix}-caminho-{i}.png"));
        }
    }
    double secs = (DateTime.UtcNow - t0).TotalSeconds;
    Console.WriteLine($"   {Ev(fin)} ({secs:F1} s)");
    return (fin, secs);
}

// mv: move_to a 10, 30 e 60 m à frente do jogador (lugar aberto: planície de Whiterun, perto do Riverwood), andando e
// correndo; cancelamento por nova ordem; destino no ar (20 m acima) → stuck. Prova: success + distância final ≤ 2,5 m
// + prints (caminho e chegada, a companheira na tela).
async Task MoveDistances()
{
    Directory.CreateDirectory(outDir);
    lock (events) events.Clear();
    var c = await EnsureCompanion();
    if (c is null) return;
    var start = await Me();
    foreach (var (m, run) in new[] { (10.0, false), (30.0, false), (60.0, true) })
    {
        var me = await Me();
        await raw.Companion.ControlCompanionAsync(new ControlCompanionRequest { Session = session, CompanionId = c.Ref.Id, Wait = new CompanionWait() });
        var target = Ahead(start, m, 0);
        var (fin, secs) = await MoveAndWait(c.Ref.Id, target, run, $"mv-{m:0}m");
        var cn = await Npc(c.Ref.Id);
        double d = Dist2D(cn.Position, target);
        Check($"move_to {m:0} m: success, chegou a ≤ 2,5 m", fin is not null && fin.Data["success"].BoolValue && d <= 2.5, $"d={d:F1} m em {secs:F0} s, dz={cn.Position.Z - me.Position.Z:F1}");
        await FaceEachOther(c.Ref.Id, 3.0);
        await Shot(Path.Combine(outDir, $"mv-{m:0}m-chegou.png"));
        // Volta o jogador ao ponto de partida (o próximo alvo é medido de lá).
        await raw.Player.TeleportAsync(new TeleportRequest { Session = session, Position = start.Position });
        await Task.Delay(800);
        await raw.Player.LookAsync(new LookRequest { Session = session, Delta = new Rotation { Yaw = start.Rotation.Yaw - (await Me()).Rotation.Yaw }, DurationMs = 0 });
    }
    // Cancelamento: move_to 40 m e, 3 s depois, wait → o move_to termina interrupted e ela para.
    lock (events) events.RemoveAll(e => e.Type == "companion.action_finished");
    await Order("move_to 40 m (para cancelar)", c.Ref.Id, q => q.MoveTo = new CompanionMoveTo { Position = Ahead(start, 40, 0), Speed = 1 });
    await Task.Delay(3000);
    await Order("wait (cancela)", c.Ref.Id, q => q.Wait = new CompanionWait());
    var canc = await WaitEvent("companion.action_finished", 8000, e => e.Data["action"].StringValue == "move_to");
    Console.WriteLine($"   {Ev(canc)}");
    Check("nova ordem cancela: reason interrupted", canc is not null && canc.Data.TryGetValue("reason", out var cr) && cr.StringValue == "interrupted");
    var p1 = (await Npc(c.Ref.Id)).Position;
    await Task.Delay(3000);
    var p2 = (await Npc(c.Ref.Id)).Position;
    Check("depois de cancelar ela fica parada (< 1 m em 3 s)", Dist2D(p1, p2) < 1.0, $"{Dist2D(p1, p2):F2} m");
    // Destino impossível: 20 m acima do chão → stuck (sem progresso 10 s) ou timeout, nunca success.
    var air = Ahead(start, 8, 20);
    var (af, asecs) = await MoveAndWait(c.Ref.Id, air, false, "mv-ar", 60000);
    Check("destino no ar: falha stuck (não success)", af is not null && !af.Data["success"].BoolValue && af.Data["reason"].StringValue == "stuck", $"{asecs:F0} s");
}

// mvh <pasta> x y z: destino com desnível (escolhido em jogo, ex.: do mercado de Whiterun ao alto da escadaria do
// Dragonsreach, ~15 m acima). Prova: success, ≤ 2,5 m no plano e |dz| ≤ 2 m do alvo, print dela lá em cima.
async Task MoveHeight()
{
    Directory.CreateDirectory(outDir);
    lock (events) events.Clear();
    var c = await EnsureCompanion();
    if (c is null) return;
    var inv = System.Globalization.CultureInfo.InvariantCulture;
    var target = new V { X = double.Parse(args[2], inv), Y = double.Parse(args[3], inv), Z = double.Parse(args[4], inv) };
    var c0 = await Npc(c.Ref.Id);
    Console.WriteLine($"   desnível: {target.Z - c0.Position.Z:F1} m, distância {Dist2D(c0.Position, target):F1} m");
    var (fin, secs) = await MoveAndWait(c.Ref.Id, target, true, "mvh");
    var cn = await Npc(c.Ref.Id);
    Check("move_to com desnível: success, ≤ 2,5 m e |dz| ≤ 2 m", fin is not null && fin.Data["success"].BoolValue && Dist2D(cn.Position, target) <= 2.5 && Math.Abs(cn.Position.Z - target.Z) <= 2.0,
        $"d={Dist2D(cn.Position, target):F1} dz={cn.Position.Z - target.Z:F1} em {secs:F0} s");
    await raw.Player.TeleportAsync(new TeleportRequest { Session = session, Position = new V { X = target.X + 3, Y = target.Y, Z = target.Z + 0.5 } });
    await Task.Delay(1000);
    await raw.Player.LookAsync(new LookRequest { Session = session, EntityId = c.Ref.Id, DurationMs = 0 });
    await Shot(Path.Combine(outDir, "mvh-chegou.png"));
}

// mvdoor <pasta> <porta>: começa num interior (ex.: Sleeping Giant Inn, "coc RiverwoodSleepingGiantInn") com a
// companheira perto; o jogador sai pela porta (activate) e manda ela ir até 3 m dele lá fora. Prova: success, ela no
// mesmo mundo do jogador (exterior) a ≤ 3 m do alvo, print dela do lado de fora; log "move_to" do plugin.
async Task MoveDoor()
{
    Directory.CreateDirectory(outDir);
    lock (events) events.Clear();
    var c = await EnsureCompanion();
    if (c is null) return;
    await Order("wait (fica dentro)", c.Ref.Id, q => q.Wait = new CompanionWait());
    var inside = await Me();
    Console.WriteLine($"   dentro: mundo {inside.World}");
    await PlayerActivate(args[2]);   // o jogador passa a porta de carregamento
    await Task.Delay(6000);
    var outside = await Me();
    Check("jogador saiu (mundo mudou)", outside.World != inside.World, $"{inside.World} -> {outside.World}");
    var target = Ahead(outside, 3, 0);
    var (fin, secs) = await MoveAndWait(c.Ref.Id, target, false, "mvdoor");
    var list = await raw.Companion.ListCompanionsAsync(new ListCompanionsRequest { Session = session });
    var cn = list.Companions.FirstOrDefault();
    Check("move_to pela porta: success, ela lá fora a ≤ 3 m do alvo", fin is not null && fin.Data["success"].BoolValue && cn is not null && cn.World == outside.World && Dist2D(cn.Position, target) <= 3.0,
        cn is null ? "(sem companheira)" : $"mundo {cn.World} d={Dist2D(cn.Position, target):F1} em {secs:F0} s");
    if (cn is not null) await FaceEachOther(cn.Ref.Id, 3.0);
    await Shot(Path.Combine(outDir, "mvdoor-la-fora.png"));
}

// chest50: baú (TreasBanditChest) 50 m à frente; a companheira vai até ele (pacote de viagem) e saqueia. Prova:
// success, kind container, items não vazio, ela ≤ 3 m do baú no fim, prints no caminho e no baú.
async Task Chest50()
{
    Directory.CreateDirectory(outDir);
    lock (events) events.Clear();
    var c = await EnsureCompanion();
    if (c is null) return;
    var me = await Me();
    var chest = await Step("Spawn baú a 50 m", async () => await raw.World.SpawnEntityAsync(new SpawnEntityRequest { Session = session, Type = "Skyrim.esm|0x03AC21", Position = Ahead(me, 50, 0) }), e => $"{e!.Ref.Id} {Fmt(e.Position)}");
    if (chest is null) return;
    await Task.Delay(1500);
    lock (events) events.RemoveAll(e => e.Type == "companion.action_finished");
    var t0 = DateTime.UtcNow;
    await Order($"interact {chest.Ref.Id} (50 m)", c.Ref.Id, q => q.Interact = new CompanionInteract { EntityId = chest.Ref.Id });
    Event? fin = null;
    for (int i = 0; fin is null && i < 30; i++)
    {
        fin = await WaitEvent("companion.action_finished", 4000, e => e.Data["action"].StringValue == "interact");
        if (fin is null && i < 3)
        {
            await raw.Player.LookAsync(new LookRequest { Session = session, EntityId = c.Ref.Id, DurationMs = 0 });
            await Shot(Path.Combine(outDir, $"chest50-caminho-{i}.png"));
        }
    }
    Console.WriteLine($"   {Ev(fin)} ({(DateTime.UtcNow - t0).TotalSeconds:F0} s)");
    var cn = await Npc(c.Ref.Id);
    Check("interact a 50 m: success, container, items", fin is not null && fin.Data["success"].BoolValue && fin.Data["kind"].StringValue == "container" && HasItems(fin));
    Check("ela está no baú (≤ 3 m)", Dist2D(cn.Position, chest.Position) <= 3.0, $"d={Dist2D(cn.Position, chest.Position):F1} m");
    await FaceEachOther(c.Ref.Id, 3.0);
    await Shot(Path.Combine(outDir, "chest50-no-bau.png"));
}

// cloth <pasta> [avatar]: avatar com física de tecido (padrão lucy_traje, com <avatar>.physics.json); prints de lado
// parada, andando, correndo e logo depois de parar (a saia/capa balança: a diferença entre os prints é a prova) e as
// linhas "tecido:" do log (cadeias carregadas, custo por quadro).
async Task Cloth()
{
    Directory.CreateDirectory(outDir);
    lock (events) events.Clear();
    var avatar = args.Length > 2 ? args[2] : "lucy_traje";
    var c = await EnsureCompanion();
    if (c is null) return;
    await Order($"appearance {avatar}", c.Ref.Id, q => q.Appearance = new CompanionAppearance { Avatar = avatar });
    await Task.Delay(3000);
    c = (await raw.Companion.ListCompanionsAsync(new ListCompanionsRequest { Session = session })).Companions[0];
    await Order("wait", c.Ref.Id, q => q.Wait = new CompanionWait());
    // De lado: o jogador a 4 m, perpendicular ao caminho que ela vai fazer (para a frente dela).
    var cs = await Npc(c.Ref.Id);
    double yaw = cs.Rotation.Yaw * Math.PI / 180;
    var side = new V { X = cs.Position.X + Math.Cos(yaw) * 4, Y = cs.Position.Y - Math.Sin(yaw) * 4, Z = cs.Position.Z + 0.3 };
    await raw.Player.TeleportAsync(new TeleportRequest { Session = session, Position = side });
    await Task.Delay(800);
    await raw.Player.LookAsync(new LookRequest { Session = session, EntityId = c.Ref.Id, DurationMs = 0 });
    await Shot(Path.Combine(outDir, "tecido-0-parada.png"));
    var dest = new V { X = cs.Position.X + Math.Sin(yaw) * 14, Y = cs.Position.Y + Math.Cos(yaw) * 14, Z = cs.Position.Z };
    lock (events) events.RemoveAll(e => e.Type == "companion.action_finished");
    await Order("move_to 14 m correndo", c.Ref.Id, q => q.MoveTo = new CompanionMoveTo { Position = dest, Speed = 2 });
    for (int i = 0; i < 4; i++)
    {
        await Task.Delay(700);
        await raw.Player.LookAsync(new LookRequest { Session = session, EntityId = c.Ref.Id, DurationMs = 0 });
        await Shot(Path.Combine(outDir, $"tecido-1-correndo-{i}.png"));
    }
    await WaitEvent("companion.action_finished", 30000, e => e.Data["action"].StringValue == "move_to");
    await Shot(Path.Combine(outDir, "tecido-2-parou.png"));
    await Task.Delay(1500);
    await Shot(Path.Combine(outDir, "tecido-3-assentou.png"));
    foreach (var l in PluginLog("tecido")) Console.WriteLine($"   log: {l}");
    Check("log: física carregada para o avatar", PluginLog("tecido:").Any(l => l.Contains(avatar) && l.Contains("cadeia")));
}

// poses <pasta> <avatar>: o avatar parado (frente e lado), andando, correndo, pulando, sentado e girando rápido, sempre
// com o jogador de lado a ~4 m. Prints <avatar>-<pose>[-i].png. Pulo e sentar por evento de animação (MB_POSE_JUMP,
// MB_POSE_SIT: eventos do grafo; padrão JumpStandingStart / IdleSitCrossLeggedEnter).
async Task Poses()
{
    Directory.CreateDirectory(outDir);
    lock (events) events.Clear();
    var avatar = args[2];
    var c = await EnsureCompanion();
    if (c is null) return;
    var spot = await Me();
    // Enquadramento: MB_POSE_DIST (m, padrão 2,8) para frente/lado; MB_POSE_FOV (campo de visão, ex. 80) para caber o
    // corpo inteiro; MB_POSE_CLEAN=1 esconde a grama (tg) e o HUD (tm: sem mira nem "Talk"), devolvidos no fim.
    double dist = double.Parse(Environment.GetEnvironmentVariable("MB_POSE_DIST") ?? "2.8", System.Globalization.CultureInfo.InvariantCulture);
    var fov = Environment.GetEnvironmentVariable("MB_POSE_FOV");
    bool clean = Environment.GetEnvironmentVariable("MB_POSE_CLEAN") == "1";
    if (fov is not null) await Console_($"fov {fov}");
    // tcai/tdetect: sem combate nem detecção (ela não saca a arma por um lobo ao longe).
    if (clean) { await Console_("tg"); await Console_("tm"); await Console_("tcai"); await Console_("tdetect"); }
    await Order($"appearance {avatar}", c.Ref.Id, q => q.Appearance = new CompanionAppearance { Avatar = avatar });
    await Task.Delay(3000);
    c = (await raw.Companion.ListCompanionsAsync(new ListCompanionsRequest { Session = session })).Companions[0];
    await Order("stop", c.Ref.Id, q => q.Stop = new CompanionStop());
    await Task.Delay(4000);
    await FaceEachOther(c.Ref.Id, dist);
    await Shot(Path.Combine(outDir, $"{avatar}-parada-frente.png"));
    async Task Front(double m)
    {
        var cs = await Npc(c.Ref.Id);
        double yw = cs.Rotation.Yaw * Math.PI / 180;
        await raw.Player.TeleportAsync(new TeleportRequest { Session = session, Position = new V { X = cs.Position.X + Math.Sin(yw) * m, Y = cs.Position.Y + Math.Cos(yw) * m, Z = cs.Position.Z + 0.3 } });
        await Task.Delay(700);
        await raw.Player.LookAsync(new LookRequest { Session = session, EntityId = c.Ref.Id, DurationMs = 0 });
        await Task.Delay(300);
    }
    // De costas: ela olha para um ponto 20 m à frente do roteiro e o jogador fica atrás dela.
    async Task Back(double m, string shot)
    {
        var cs = await Npc(c.Ref.Id);
        var ahead = Ahead(new EntityState { Position = cs.Position, Rotation = spot.Rotation }, 20, 0);
        ahead.Z = cs.Position.Z + 1.5;
        await raw.Companion.ControlCompanionAsync(new ControlCompanionRequest { Session = session, CompanionId = c.Ref.Id, LookAt = new CompanionLookAt { Position = ahead } });
        double yw = spot.Rotation.Yaw * Math.PI / 180;
        await raw.Player.TeleportAsync(new TeleportRequest { Session = session, Position = new V { X = cs.Position.X - Math.Sin(yw) * m, Y = cs.Position.Y - Math.Cos(yw) * m, Z = cs.Position.Z + 0.3 } });
        await Task.Delay(1800);
        await raw.Player.LookAsync(new LookRequest { Session = session, EntityId = c.Ref.Id, DurationMs = 0 });
        await Task.Delay(400);
        await Shot(Path.Combine(outDir, shot));
    }
    // Closes (MB_POSE_CLOSE=1): tecido (peito/cintura) a 0,9 m e cabelo/rosto a 1,4 m, de frente.
    if (Environment.GetEnvironmentVariable("MB_POSE_CLOSE") == "1")
    {
        await Front(0.9);
        await Shot(Path.Combine(outDir, $"{avatar}-close-tecido.png"));
        await Front(1.4);
        await Shot(Path.Combine(outDir, $"{avatar}-close-cabelo.png"));
    }
    async Task Side(double m)
    {
        var cs = await Npc(c.Ref.Id);
        double yw = cs.Rotation.Yaw * Math.PI / 180;
        await raw.Player.TeleportAsync(new TeleportRequest { Session = session, Position = new V { X = cs.Position.X + Math.Cos(yw) * m, Y = cs.Position.Y - Math.Sin(yw) * m, Z = cs.Position.Z + 0.3 } });
        await Task.Delay(700);
        await raw.Player.LookAsync(new LookRequest { Session = session, EntityId = c.Ref.Id, DurationMs = 0 });
        await Task.Delay(300);
    }
    // Ela vira para a frente do roteiro (MB_E2E_YAW) e o jogador fica de lado.
    var cs0 = await Npc(c.Ref.Id);
    var fwd = Ahead(new EntityState { Position = cs0.Position, Rotation = spot.Rotation }, 1, 0);
    await Order("look_at frente", c.Ref.Id, q => q.LookAt = new CompanionLookAt { Position = fwd });
    await Task.Delay(1500);
    await Side(dist);
    await Shot(Path.Combine(outDir, $"{avatar}-parada-lado.png"));
    foreach (var (pose, m, spd) in new[] { ("andando", 12.0, 1), ("correndo", double.Parse(Environment.GetEnvironmentVariable("MB_POSE_RUN_M") ?? "28", System.Globalization.CultureInfo.InvariantCulture), 2) })
    {
        var st = await Npc(c.Ref.Id);
        var dest = Ahead(new EntityState { Position = st.Position, Rotation = spot.Rotation }, m, 0);
        lock (events) events.RemoveAll(e => e.Type == "companion.action_finished");
        await Order($"move_to {m} m {pose}", c.Ref.Id, q => q.MoveTo = new CompanionMoveTo { Position = dest, Speed = spd });
        await Task.Delay(1200);
        // De costas (parada ela se vira para o jogador): atrás dela, no rumo do destino, enquanto anda/corre.
        {
            var shots = pose == "andando" ? new[] { (dist, "costas"), (1.4, "close-costas") } : new[] { (dist + 1.0, "correndo-costas-0"), (dist + 1.0, "correndo-costas-1"), (dist + 1.0, "correndo-costas-2") };
            foreach (var (bm, bn) in shots)
            {
                var cs = await Npc(c.Ref.Id);
                double dx = dest.X - cs.Position.X, dy = dest.Y - cs.Position.Y, dl = Math.Max(0.1, Math.Sqrt(dx * dx + dy * dy));
                if (dl < 4.0) break;
                double lead = spd == 2 ? 2.5 : 0.4;   // ela anda ~0,4 s até o print
                await raw.Player.TeleportAsync(new TeleportRequest { Session = session, Position = new V { X = cs.Position.X + dx / dl * (lead - bm), Y = cs.Position.Y + dy / dl * (lead - bm), Z = cs.Position.Z + 0.3 } });
                await raw.Player.LookAsync(new LookRequest { Session = session, Position = new V { X = cs.Position.X + dx / dl * (lead + 1.0), Y = cs.Position.Y + dy / dl * (lead + 1.0), Z = cs.Position.Z + 1.0 }, DurationMs = 0 });
                var k0 = await Npc(c.Ref.Id);
                var sw0 = System.Diagnostics.Stopwatch.StartNew();
                await Shot(Path.Combine(outDir, $"{avatar}-{bn}.png"));
                var k1 = await Npc(c.Ref.Id);
                double vb = Math.Sqrt(Math.Pow(k1.Position.X - k0.Position.X, 2) + Math.Pow(k1.Position.Y - k0.Position.Y, 2)) / Math.Max(0.05, sw0.Elapsed.TotalSeconds);
                Check($"{bn}: ela em movimento no print", vb >= (spd == 2 ? 3.0 : 0.8), $"{vb:F1} m/s");
            }
        }
        // De lado com ela em movimento: o jogador vai para o ponto ao lado de onde ela estará em ~0,5 s; a velocidade
        // dela é medida em volta do print (dois estados, 250 ms) e o print só conta com ela andando/correndo de fato.
        double minV = spd == 2 ? 3.0 : 0.8;
        for (int i = 0; i < 3; i++)
        {
            var a0 = await Npc(c.Ref.Id);
            await Task.Delay(250);
            var a1 = await Npc(c.Ref.Id);
            double vx = (a1.Position.X - a0.Position.X) / 0.25, vy = (a1.Position.Y - a0.Position.Y) / 0.25, v0 = Math.Sqrt(vx * vx + vy * vy);
            double ux = v0 > 0.1 ? vx / v0 : 0, uy = v0 > 0.1 ? vy / v0 : 0;
            var at = new V { X = a1.Position.X + vx * 0.6 + uy * (dist + 0.5), Y = a1.Position.Y + vy * 0.6 - ux * (dist + 0.5), Z = a1.Position.Z + 0.3 };
            await raw.Player.TeleportAsync(new TeleportRequest { Session = session, Position = at });
            await Task.Delay(150);
            // olha para onde ela estará no print (o look não acompanha o alvo)
            await raw.Player.LookAsync(new LookRequest { Session = session, Position = new V { X = a1.Position.X + vx * 0.75, Y = a1.Position.Y + vy * 0.75, Z = a1.Position.Z + 1.0 }, DurationMs = 0 });
            var b0 = await Npc(c.Ref.Id);
            var sw = System.Diagnostics.Stopwatch.StartNew();
            await Shot(Path.Combine(outDir, $"{avatar}-{pose}-{i}.png"));
            var b2 = await Npc(c.Ref.Id);
            double dt = Math.Max(0.05, sw.Elapsed.TotalSeconds);   // do estado antes ao estado depois do print
            double v = Math.Sqrt(Math.Pow(b2.Position.X - b0.Position.X, 2) + Math.Pow(b2.Position.Y - b0.Position.Y, 2)) / dt;
            Check($"{pose}-{i}: ela em movimento no print", v >= minV, $"{v:F1} m/s (mín. {minV})");
            if (Dist2D(b2.Position, dest) < 3.0) break;
        }
        await WaitEvent("companion.action_finished", 30000, e => e.Data["action"].StringValue == "move_to");
        // a corrida segue no mesmo rumo (MB_POSE_RUN_BACK=1: volta na direção oposta)
        if (Environment.GetEnvironmentVariable("MB_POSE_RUN_BACK") == "1") spot.Rotation.Yaw += 180;
    }
    await Order("stop", c.Ref.Id, q => q.Stop = new CompanionStop());
    await Task.Delay(1000);
    await Side(dist);
    // Pulo por evento do grafo: numa rodada travou o jogo (motor parado, threads do plugin ociosas no dump). Só com
    // MB_POSE_JUMP=<evento> e com ela parada há 3 s.
    var jump = Environment.GetEnvironmentVariable("MB_POSE_JUMP");
    if (jump is not null) await Task.Delay(3000);
    if (jump is not null) await Step($"anim {jump}", async () => await raw.Npc.PlayAnimationAsync(new PlayAnimationRequest { Session = session, NpcId = c.Ref.Id, Animation = jump }), r => $"{r!.Code} {r.Message}");
    if (jump is not null) for (int i = 0; i < 3; i++) { await Task.Delay(150); await Shot(Path.Combine(outDir, $"{avatar}-pulando-{i}.png")); }
    await Task.Delay(2000);
    // De volta ao ponto de partida (chão limpo) antes de sentar: a corrida longa a leva para fora da estrada.
    var home0 = await Me();
    await raw.Player.TeleportAsync(new TeleportRequest { Session = session, Position = spot.Position });
    await Task.Delay(1500);
    await Console_($"prid {c.Ref.Id.Replace("0x", "")}");
    await Console_("moveto player");
    await Task.Delay(2500);
    var sit = Environment.GetEnvironmentVariable("MB_POSE_SIT") ?? "IdleSitCrossLeggedEnter";
    await Step($"anim {sit}", async () => await raw.Npc.PlayAnimationAsync(new PlayAnimationRequest { Session = session, NpcId = c.Ref.Id, Animation = sit }), r => $"{r!.Code} {r.Message}");
    await Task.Delay(3500);
    // Sentada: o jogador agachado (câmera mais baixa) para a saia caber no quadro.
    await Keys("C");
    await Task.Delay(800);
    await Front(dist);
    await Task.Delay(1000);
    await Shot(Path.Combine(outDir, $"{avatar}-sentada.png"));
    await Side(dist);
    await Shot(Path.Combine(outDir, $"{avatar}-sentada-lado.png"));
    await Keys("C");
    await raw.Npc.PlayAnimationAsync(new PlayAnimationRequest { Session = session, NpcId = c.Ref.Id, Animation = "IdleForceDefaultState" });
    await Task.Delay(2000);
    // Virando: move_to curto (3 m) para um lado e para o outro, print no meio da virada (o look_at só vira a cabeça).
    await Side(dist + 1.0);
    var cc = await Npc(c.Ref.Id);
    double yw0 = spot.Rotation.Yaw * Math.PI / 180;
    for (int i = 0; i < 3; i++)
    {
        double a = yw0 + (i % 2 == 0 ? Math.PI / 2 : -Math.PI / 2) + (i == 2 ? Math.PI : 0);
        var cur = await Npc(c.Ref.Id);
        var p = new V { X = cur.Position.X + Math.Sin(a) * 3, Y = cur.Position.Y + Math.Cos(a) * 3, Z = cur.Position.Z + 0.3 };
        await raw.Companion.ControlCompanionAsync(new ControlCompanionRequest { Session = session, CompanionId = c.Ref.Id, MoveTo = new CompanionMoveTo { Position = p, Speed = 1 } });
        await Task.Delay(450);
        await Shot(Path.Combine(outDir, $"{avatar}-girando-{i}.png"));
        await Task.Delay(2500);
    }
    if (clean) { await Console_("tg"); await Console_("tm"); await Console_("tcai"); await Console_("tdetect"); }
}

// persist <pasta>: persistência do avatar por dados (extra.avatar/avatar_worn) e troca Lucy↔Kael com inventário.
// Começa num exterior (cow Tamriel 3 -3, chão plano). Passos: lucy → célula descarregada e de volta → salvar/carregar
// → kael (troca de base) → lucy (troca de volta) → salvar/carregar com kael. Prova: avatar_worn = true depois de cada
// passo, linhas "inventário passado ... igual" do log nas trocas, e "corpo:" (sexo, esqueleto, ossos de seio).
async Task Persist()
{
    lock (events) events.Clear();
    var c = await EnsureCompanion();
    if (c is null) return;
    var home = await Me();
    async Task<EntityState?> Comp() => (await raw.Companion.ListCompanionsAsync(new ListCompanionsRequest { Session = session })).Companions.FirstOrDefault();
    async Task CheckWorn(string step, string avatar)
    {
        EntityState? cs = null;
        for (int i = 0; i < 8; i++)
        {
            cs = await Comp();
            if (cs is not null && cs.Extra.TryGetValue("avatar_worn", out var w0) && w0.BoolValue) break;
            await Task.Delay(1500);
        }
        string av = cs is not null && cs.Extra.TryGetValue("avatar", out var a) ? a.StringValue : "?";
        bool worn = cs is not null && cs.Extra.TryGetValue("avatar_worn", out var w) && w.BoolValue;
        Check($"{step}: avatar {avatar} vestido", cs is not null && av == avatar && worn, $"extra.avatar={av} avatar_worn={worn} id={cs?.Ref.Id}");
    }
    async Task Apply(string avatar)
    {
        var cs = await Comp();
        await Order($"appearance {avatar}", cs!.Ref.Id, q => q.Appearance = new CompanionAppearance { Avatar = avatar });
        await Task.Delay(9000);
    }
    async Task Back()
    {
        await Console_("cow Tamriel 3 -3");
        await Task.Delay(15000);
        await raw.Player.TeleportAsync(new TeleportRequest { Session = session, Position = home.Position });
        await Task.Delay(8000);
    }
    // Itens dela para conferir a troca: 3 lingotes de ferro e 1 picareta.
    await Console_($"prid {c.Ref.Id.Replace("0x", "")}");
    await Console_("additem 0005ACE4 3");
    await Console_("additem 000E3C16 1");
    await Apply("lucy");
    await CheckWorn("lucy aplicada", "lucy");
    // Célula dela descarregada: o jogador vai para longe (interior) e volta.
    await Console_("coc RiverwoodSleepingGiantInn");
    await Task.Delay(15000);
    await Back();
    await CheckWorn("depois de descarregar a célula e voltar", "lucy");
    await Console_("save MBTestPersist");
    await Task.Delay(4000);
    await Console_("load MBTestPersist");
    await Task.Delay(20000);
    await CheckWorn("depois de salvar/carregar", "lucy");
    await Apply("kael");
    await CheckWorn("troca lucy → kael (base masculina)", "kael");
    await Apply("lucy");
    await CheckWorn("troca kael → lucy (de volta)", "lucy");
    await Apply("kael");
    await Console_("save MBTestPersist2");
    await Task.Delay(4000);
    await Console_("load MBTestPersist2");
    await Task.Delay(20000);
    await CheckWorn("kael depois de salvar/carregar", "kael");
    foreach (var l in PluginLog("inventário")) Console.WriteLine($"   log: {l}");
    foreach (var l in PluginLog("corpo:")) Console.WriteLine($"   log: {l}");
    foreach (var l in PluginLog("vestindo de novo")) Console.WriteLine($"   log: {l}");
    var inv = PluginLog("inventário passado");
    Check("trocas: inventário igual na nova (3 trocas)", inv.Count() >= 3 && !PluginLog("não bateu").Any(), $"{inv.Count()} linha(s)");
}

// kael <pasta>: prova direta do esqueleto masculino. Para Lucy (base feminina) e Kael (base 0x830): parada SEM arma
// (fora de combate, arma guardada) de frente e de lado, e andando de lado, sempre do mesmo lugar e ângulo (prints com
// o mesmo nome e prefixo lucy-/kael-, para pôr lado a lado no relatório); e a linha "corpo:" do log (sexo da base,
// esqueleto da raça, altura da cabeça no 3D, alturas e escala). Prova: Lucy "sexo feminino ... skeleton_female.nif",
// Kael "sexo masculino ... skeleton.nif" e a cabeça do Kael mais alta no 3D (os esqueletos vanilla do SE não têm ossos
// de seio: a prova antiga dava "não" nos dois).
async Task Kael()
{
    Directory.CreateDirectory(outDir);
    lock (events) events.Clear();
    var c = await EnsureCompanion();
    if (c is null) return;
    var spot = await Me();
    var heads = new Dictionary<string, double>();
    foreach (var av in new[] { "lucy", "kael" })
    {
        await Order($"appearance {av}", c.Ref.Id, q => q.Appearance = new CompanionAppearance { Avatar = av });
        await Task.Delay(3000);
        c = (await raw.Companion.ListCompanionsAsync(new ListCompanionsRequest { Session = session })).Companions[0];
        await Console_($"prid {c.Ref.Id.Replace("0x", "")}");
        await Console_("stopcombat");
        await Order("stop", c.Ref.Id, q => q.Stop = new CompanionStop());
        // Mesmo lugar para os dois: ela 3 m à frente do ponto inicial do jogador.
        await Console_($"setpos x {Ahead(spot, 3, 0).X * 70:F0}");
        await Console_($"setpos y {Ahead(spot, 3, 0).Y * 70:F0}");
        await Task.Delay(7000);   // a arma volta para a bainha fora de combate; o watchdog registra "corpo:" em ~6 s
        await raw.Player.TeleportAsync(new TeleportRequest { Session = session, Position = spot.Position });
        await Task.Delay(800);
        await raw.Player.LookAsync(new LookRequest { Session = session, EntityId = c.Ref.Id, DurationMs = 0 });
        var me = await Me();
        await Order("lookAt jogador", c.Ref.Id, q => q.LookAt = new CompanionLookAt { EntityId = me.Ref.Id });
        await Task.Delay(1200);
        await Shot(Path.Combine(outDir, $"{av}-0-parada-frente.png"));
        var cs = await Npc(c.Ref.Id);
        double yaw = spot.Rotation.Yaw * Math.PI / 180;
        var side = new V { X = cs.Position.X + Math.Cos(yaw) * 3.5, Y = cs.Position.Y - Math.Sin(yaw) * 3.5, Z = cs.Position.Z + 0.3 };
        await raw.Player.TeleportAsync(new TeleportRequest { Session = session, Position = side });
        await Task.Delay(800);
        await raw.Player.LookAsync(new LookRequest { Session = session, EntityId = c.Ref.Id, DurationMs = 0 });
        await Shot(Path.Combine(outDir, $"{av}-1-parada-lado.png"));
        await Order("move_to 10 m andando", c.Ref.Id, q => q.MoveTo = new CompanionMoveTo { Position = Ahead(spot, 13, 0), Speed = 1 });
        await Task.Delay(2500);
        await raw.Player.LookAsync(new LookRequest { Session = session, EntityId = c.Ref.Id, DurationMs = 0 });
        await Shot(Path.Combine(outDir, $"{av}-2-andando-lado.png"));
        await WaitEvent("companion.action_finished", 30000, e => e.Data["action"].StringValue == "move_to");
        var body = PluginLog("corpo:", 1).LastOrDefault() ?? "";
        Console.WriteLine($"   log: {body}");
        bool male = av == "kael";
        // Esqueleto no 3D: a cabeça acima da raiz (por escala); o masculino vanilla é mais alto. Compara os dois no fim.
        var hm = System.Text.RegularExpressions.Regex.Match(body, @"ombros ([0-9.]+) u");
        if (hm.Success) heads[av] = double.Parse(hm.Groups[1].Value, System.Globalization.CultureInfo.InvariantCulture);
        Check($"{av}: base {(male ? "masculina" : "feminina")} e esqueleto {(male ? "masculino" : "feminino")} da raça",
            body.Contains(male ? "sexo masculino" : "sexo feminino") && body.Contains(male ? "Character Assets\\skeleton.nif" : "skeleton_female.nif"));
        await raw.Player.TeleportAsync(new TeleportRequest { Session = session, Position = spot.Position });
        await Task.Delay(800);
    }
    Check("3D: ombros do Kael mais largos que os da Lucy (esqueleto masculino carregado)", heads.TryGetValue("kael", out var hk) && heads.TryGetValue("lucy", out var hl) && hk > hl + 0.5,
        string.Join(" ", heads.Select(kv => $"{kv.Key}={kv.Value:F1}")));
}

static class ConsoleSel { public static string? Ref; }
