from collections import deque
from copy import deepcopy
import json
from pathlib import Path
from bench.protocol import Workload
from bench.tests.controls import Driver, make_trial, metadata
from bench.report import compare
from workload.driver import ROOT, expression
w = Workload.load(24)
original = []
for line in (ROOT/'evidence'/'jae-chrome.jsonl').read_bytes().splitlines():
    row = json.loads(line)
    if row['event']=='session':
        size, server = row['size'], row['origin']
        if size==24: origin=server
    elif row['event'] in ('ready','action') and size==24:
        task=next(t for t in w.tasks if t['id']==row['id'])
        a=None
        if row['event']=='action': a=task['setup' if row['phase']=='setup' else 'actions'][row['index']]
        elif row['phase']!='setup' and task['role']=='background': continue
        original.append((row['id'],expression(a),row['state']))
class Replay(Driver):
    def __init__(self,clock):
        super().__init__(clock)
        self.observations=deque(original)
        self.last={}
    def evaluate(self,task,script,deadline):
        self.clock.sleep(.01)
        i=task['id']
        if self.observations:
            tab,exp,state=self.observations.popleft()
            assert (tab,exp)==(i,script)
            self.last[i]=state
        else:
            state=dict(self.last[i],hidden=self.current!=i)
            if task['role']=='background':
                state['progress']+=4096
                state['hiddenProgress']=state['progress']
        return state,False if self.chrome else None
for suite in ('policy','final'):
    run=metadata(w,suite)
    samples=[make_trial(w,run,n,1000 if s['variant']==run['order'][0]['variant'] else 700, Replay,origin) for n,s in enumerate(run['order'])]
    for mode in ('original','observed_deactivation','final_unloaded','missing_draft','missing_tab'):
        trials=deepcopy(samples)
        target='minimal-off' if suite=='policy' else 'full-on'
        tab='t09' if suite=='policy' else 't04'
        for trial in trials:
            if trial['variant']!=target: continue
            if mode=='observed_deactivation':
                next(r for r in trial['results'] if r['id']==tab and r['cycle']==2)['deactivated']=True
            elif mode=='final_unloaded':
                for stage in ('before','after'):
                    next(r for r in trial['final'][stage] if r['id']==tab)['load']='unloaded'
            elif mode=='missing_draft':
                trial['final']['reads'][0]['state']['draft']=''
            elif mode=='missing_tab':
                trial['final']['after'].pop(0)
        report=compare(run,w,trials)
        print(suite,target,'test',mode,tab,'status',report['status'],'failures',len(report['errors']), 'deactivations',report.get('summary',{}).get(target,{}).get('deactivations'))