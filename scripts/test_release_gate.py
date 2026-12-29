import unittest
from release_gate import check_pr,check_jobs,EXPECTED_JOBS
HEAD='1'*40; MAIN='2'*40
def pr(**kw):
    return dict(merged=True,base={'ref':'main'},merge_commit_sha=MAIN,head={'sha':HEAD,'ref':'automation/tdlib-1.8.73-61f2c63ee8aa'},user={'login':'github-actions[bot]'},**kw)
def review(state='APPROVED',head=HEAD,who='independent-reviewer',i=1):
    return {'id':i,'state':state,'commit_id':head,'user':{'login':who}}
class TestGate(unittest.TestCase):
    def test_exact_independent_approval_and_complete_ci(self):
        self.assertEqual(check_pr(pr(),[review()],MAIN,'independent-reviewer'),HEAD)
        check_jobs([{'name':name,'conclusion':'success'} for name in EXPECTED_JOBS])
    def test_stale_dismissed_comment_and_self_review_denied(self):
        for reviews,who in [([review(head='3'*40)],'independent-reviewer'),([review(),review('DISMISSED',i=2)],'independent-reviewer'),([review('COMMENTED')],'independent-reviewer'),([review(who='github-actions[bot]')],'github-actions[bot]')]:
            with self.assertRaises(SystemExit):check_pr(pr(),reviews,MAIN,who)
    def test_rehearsal_pr_cannot_release(self):
        candidate=pr()
        candidate['base']['ref']='rehearsal/tdlib-1.8.72-base'
        with self.assertRaises(SystemExit):check_pr(candidate,[review()],MAIN,'independent-reviewer')
        candidate=pr();candidate['head']['ref']='rehearsal/upgrade-tdlib-1.8.73-61f2c63ee8aa'
        with self.assertRaises(SystemExit):check_pr(candidate,[review()],MAIN,'independent-reviewer')
    def test_incomplete_or_cancelled_ci_denied(self):
        with self.assertRaises(SystemExit):check_jobs([])
        jobs=[{'name':n,'conclusion':'success'} for n in EXPECTED_JOBS]
        jobs[0]['conclusion']='cancelled'
        with self.assertRaises(SystemExit):check_jobs(jobs)
if __name__=='__main__':unittest.main()
