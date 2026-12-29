#!/usr/bin/env python3
"""Read-only exact-head release evidence. No merge, write, or publish operation."""
import argparse,json,os,re,subprocess
EXPECTED_JOBS={'rust (ubuntu-24.04)','rust (macos-15)','rust (windows-2025)',
               'native-linux','consumer-linux','native-macos','consumer-macos'}
SHA=re.compile(r'[0-9a-f]{40}')
def require(ok,message):
    if not ok: raise SystemExit(message)
def check_pr(pr,reviews,main,reviewer):
    require(pr.get('merged') and pr.get('base',{}).get('ref')=='main','PR is not merged into main')
    require(pr.get('merge_commit_sha')==main,'PR merge commit is not the release head')
    head_ref=pr.get('head',{}).get('ref','')
    require(re.fullmatch(r'automation/tdlib-\d+\.\d+\.\d+-[0-9a-f]{12}',head_ref),
            'only normal upstream candidate branches can release; rehearsal is forbidden')
    head=pr.get('head',{}).get('sha','')
    require(SHA.fullmatch(head),'missing exact review head')
    require(pr.get('user',{}).get('login')!=reviewer,'reviewer is the PR author')
    # A comment alone is not an approval; a later dismissal or change request
    # invalidates the review. Accept only an exact-head GitHub APPROVED verdict.
    relevant=[r for r in reviews if r.get('user',{}).get('login')==reviewer and
              r.get('state') in {'APPROVED','CHANGES_REQUESTED','DISMISSED'}]
    require(relevant,'no formal review from configured independent reviewer')
    latest=max(relevant,key=lambda r:r.get('id',0))
    require(latest.get('state')=='APPROVED' and latest.get('commit_id')==head,
            'independent approval is missing, stale or dismissed')
    return head
def check_jobs(jobs):
    actual={j['name']:j.get('conclusion') for j in jobs}
    require(EXPECTED_JOBS.issubset(actual),'full native CI jobs missing')
    require(all(actual[n]=='success' for n in EXPECTED_JOBS),'full native CI not green')
def gh_json(*args):
    return json.loads(subprocess.check_output(['gh',*args],text=True))
def check_ci(repo,sha):
    runs=gh_json('run','list','--repo',repo,'--workflow','ci.yml','--commit',sha,
                 '--status','success','--json','databaseId,headSha,conclusion,event','--limit','20')
    for run in runs:
        if run.get('headSha')!=sha or run.get('conclusion')!='success' or run.get('event') not in {'push','workflow_dispatch'}:continue
        data=gh_json('api',f"repos/{repo}/actions/runs/{run['databaseId']}/jobs?filter=latest&per_page=100")
        try:check_jobs(data['jobs'])
        except SystemExit:continue
        return run['databaseId']
    raise SystemExit(f'no successful full exact-head CI for {sha}')
def main():
    p=argparse.ArgumentParser()
    p.add_argument('--repo',required=True);p.add_argument('--main-sha',required=True)
    p.add_argument('--pr',type=int,required=True);p.add_argument('--reviewer',required=True)
    a=p.parse_args()
    require(os.environ.get('TDLIB_RELEASE_ENABLED')=='true','release disabled pending verified repository settings')
    require(a.pr>0 and SHA.fullmatch(a.main_sha) and re.fullmatch(r'[A-Za-z0-9][A-Za-z0-9-]*(?:\\[bot\\])?',a.reviewer),'invalid release gate inputs')
    branch=gh_json('api',f'repos/{a.repo}/branches/main')
    require(branch.get('protected') and branch.get('commit',{}).get('sha')==a.main_sha,
            'main must be protected and at the exact release head')
    pr=gh_json('api',f'repos/{a.repo}/pulls/{a.pr}')
    pages=gh_json('api',f'repos/{a.repo}/pulls/{a.pr}/reviews?per_page=100','--paginate','--slurp')
    head=check_pr(pr,[r for page in pages for r in page],a.main_sha,a.reviewer)
    reviewed_run=check_ci(a.repo,head)
    merged_run=check_ci(a.repo,a.main_sha)
    print(json.dumps({'reviewed_head':head,'reviewed_ci_run':reviewed_run,
                      'release_head':a.main_sha,'release_ci_run':merged_run,'reviewer':a.reviewer}))
if __name__=='__main__':main()
