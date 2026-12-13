#!/usr/bin/env node
// Deterministic protocol fixture, never invokes a model or a tool.
import {mkdirSync,readFileSync,writeFileSync} from 'node:fs'
import {join} from 'node:path'
import {randomUUID} from 'node:crypto'
const args=process.argv.slice(2)
if(args.includes('--version')) {console.log('fixture-claude 1.0 (not a real Agent)');process.exit(0)}
const home=process.env.CLAUDE_CONFIG_DIR
if(!home)throw new Error('fixture requires isolated CLAUDE_CONFIG_DIR')
mkdirSync(home,{recursive:true})
const resumeAt=args.indexOf('--resume')
const id=resumeAt>=0?args[resumeAt+1]:randomUUID()
if(!/^[a-zA-Z0-9-]+$/.test(id))throw new Error('invalid fixture session id')
const statePath=join(home,`${id}.fixture.json`)
let history=[]
if(resumeAt>=0)history=JSON.parse(readFileSync(statePath,'utf8'))
const prompt=args.at(-1)
history.push(prompt)
writeFileSync(statePath,JSON.stringify(history))
const send=value=>console.log(JSON.stringify(value))
send({type:'system',subtype:'init',session_id:id})
const response=history.length>1?`模拟恢复成功：第 ${history.length} 轮。上一条内容：${history.at(-2)}。本次：${prompt}`:`模拟第一轮已保存：${prompt}`
const wait=ms=>new Promise(resolve=>setTimeout(resolve,ms))
await wait(800)
send({type:'assistant',message:{content:[{type:'text',text:response.slice(0,12)}]}})
await wait(3000)
send({type:'assistant',message:{content:[{type:'text',text:response.slice(12)}]}})
send({type:'result',session_id:id,result:response,is_error:false})
