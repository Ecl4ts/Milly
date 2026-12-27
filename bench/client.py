"""The discord.py side of the memory benchmark. See bench/README.md."""
import sys

import discord
import yarl
from discord.gateway import DiscordWebSocket

api, gateway = sys.argv[1:3]
discord.http.Route.BASE = api
DiscordWebSocket.DEFAULT_GATEWAY = yarl.URL(gateway + '/')

intents = discord.Intents.default()
intents.members = True
intents.message_content = True
client = discord.Client(intents=intents, guild_ready_timeout=3.0)


@client.event
async def on_ready():
    members = sum(len(guild.members) for guild in client.guilds)
    print(f'ready guilds={len(client.guilds)} members={members}', flush=True)


client.run('token', log_handler=None)
