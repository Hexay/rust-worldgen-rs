"""custom_readback.py TRACE [SETTINGS.json]: the capture's World.Config as f32 bits beside the
port's `worldConfig` (generate --out's .settings.json). Exit status = members that differ."""
import json, struct, sys

KEYS = ['PercentageTier0', 'PercentageTier1', 'PercentageTier2', 'PercentageBiomeArid',
        'PercentageBiomeTemperate', 'PercentageBiomeTundra', 'PercentageBiomeArctic', 'PercentageBiomeJungle']
bits = lambda x: hex(struct.unpack('<I', struct.pack('<f', x))[0])
game = json.load(open(sys.argv[1] + '/world.json', encoding='utf-8-sig'))['config']
port = json.load(open(sys.argv[2]))['worldConfig'] if len(sys.argv) > 2 else {}
bad = 0
for k in KEYS:
    g, p = bits(game[k]), (bits(port[k]) if k in port else '-')
    bad += p not in ('-', g)
    print(f'{k:26} game {g}  port {p}  {"" if p in ("-", g) else "DIFF"}')
for k, v in game.items():
    if k not in KEYS and k != 'JsonString' and k in port and port[k] != v:
        bad += 1
        print(f'{k:26} game {v}  port {port[k]}  DIFF')
print('readback', 'SAME' if bad == 0 else f'{bad} DIFF')
sys.exit(bad)
