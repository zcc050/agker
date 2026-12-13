#!/usr/bin/env node
// Deterministic collaboration fixture. No model calls, tools, network or user files.
import {appendFileSync, mkdirSync} from 'node:fs'
import path from 'node:path'
import {randomUUID} from 'node:crypto'
if(process.argv.includes('--version')){console.log('fixture-collaboration 1 (not a real Agent)');process.exit(0)}
if(!process.env.CLAUDE_CONFIG_DIR || !process.env.HOME) throw Error('isolated fixture HOME required')
const prompt=process.argv.at(-1), session=randomUUID()
mkdirSync(process.env.CLAUDE_CONFIG_DIR,{recursive:true})
appendFileSync(path.join(process.env.HOME,'fixture-turns.jsonl'),JSON.stringify({prompt,session})+'\n')
const role=prompt.match(/Current step role[^\n]*:\n([^\n]+)/)?.[1] || 'unknown'
const ownInstruction=prompt.split('Current step instruction')[1]?.split('Previous completed')[0] || ''
const failed=ownInstruction.includes('[FIXTURE_FAIL]')
const send=o=>console.log(JSON.stringify(o)), wait=ms=>new Promise(r=>setTimeout(r,ms))
send({type:'system',subtype:'init',session_id:session})
await wait(600)
send({type:'assistant',message:{content:[{type:'text',text:`FIXTURE_OUTPUT_${role}: `}]}})
await wait(ownInstruction.includes('[FIXTURE_SLOW]') ? 6500 : 1300)
const response=`FIXTURE_OUTPUT_${role}: isolated deterministic ${failed?'failure':'success'}`
send({type:'assistant',message:{content:[{type:'text',text:`isolated deterministic ${failed?'failure':'success'}`}]}})
send({type:'result',session_id:session,result:response,is_error:failed})
if(failed)process.exitCode=1
