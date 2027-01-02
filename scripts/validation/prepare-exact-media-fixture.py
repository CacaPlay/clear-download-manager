"""Decode only the project's synthetic silent/test-pattern fixture into an isolated QA folder.

Reproduction:
ffmpeg -f lavfi -i testsrc2=s=1280x720:r=30 -t 1 -an -c:v libx264 -crf 39 -pix_fmt yuv420p v.mp4
ffmpeg -f lavfi -i testsrc2=s=1920x1080:r=30 -t 1 -an -c:v libx264 -crf 43 -pix_fmt yuv420p hd.mp4
ffmpeg -f lavfi -i anullsrc=r=48000:cl=stereo -t 1 -vn -c:a aac a.m4a
No third-party media or music. SHA checks pin the exact tiny fixture.
"""
import argparse
import base64
import hashlib
from pathlib import Path

ROOT=Path(__file__).resolve().parent/'fixtures'
EXPECTED={
    'hd.mp4':'03ab7c405e385c294eaac5f98c9b44c931900738d235c572d91a6a9f972b5677',
    'v.mp4':'0c27ef53761251d72128253288cb6ab3e47519edb9b07897d7e474d849f478fd',
    'a.m4a':'251d954bb18312014d91ba26f2d52f4a02fb1bab5f147c7723ec35e606bcc9ea',
    'fixture.mpd':'0548664aaaaf57e669e9d2470e12693204ed90538ab16ed6393c9917fe797139',
}
def main():
    parser=argparse.ArgumentParser()
    parser.add_argument('--output',required=True,type=Path)
    args=parser.parse_args()
    args.output.mkdir(parents=True,exist_ok=False)
    for name,digest in EXPECTED.items():
        data=base64.b64decode((ROOT/f'exact-media-{name}.b64').read_text().strip(),validate=True)
        if hashlib.sha256(data).hexdigest()!=digest:
            raise ValueError(f'fixture checksum mismatch: {name}')
        (args.output/name).write_bytes(data)
    print('EXACT_SYNTHETIC_MEDIA_FIXTURE_HASHES_OK')
if __name__=='__main__':
    main()
