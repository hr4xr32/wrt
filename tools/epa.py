"""Build a compact fact table from local US EPA test-car spreadsheets."""
import csv
import hashlib
import re
import sys
from collections import defaultdict
from pathlib import Path

from openpyxl import load_workbook

root = Path(__file__).resolve().parents[1]
source = Path(sys.argv[1])


def key(make, model):
    return make.casefold().strip(), ' '.join(model.casefold().split())


def rows(path):
    if path.suffix == '.csv':
        with path.open(encoding='cp1252', errors='replace', newline='') as handle:
            yield from csv.reader(handle)
    else:
        workbook = load_workbook(path, read_only=True, data_only=True)
        try:
            yield from workbook.active.iter_rows(max_col=19, values_only=True)
        finally:
            workbook.close()


def clean(value):
    return ' '.join(str(value or '').split())


def number(value, upper):
    try:
        result = float(value)
    except (ValueError, TypeError):
        return ''
    return f'{result:g}' if 0 < result <= upper else ''


known = {}
with (root/'data/vehicles.csv').open() as file:
    for row in csv.DictReader(file):
        if row['kind'] == 'car':
            index = key(row['make_name'], row['model_name'])
            known.setdefault(index, (row['make_name'],row['model_name']))

grouped = defaultdict(set)
for link in (root/'data/epa-sources.txt').read_text().splitlines():
    path = source / link.split('/')[-1]
    stream = rows(path)
    header = next(stream)
    assert header[3:5] and 'Make' in header[3] and 'Horsepower' in header[10] and 'Drive System' in header[17], path
    for row in stream:
        if len(row)<19 or not clean(row[0]).isdigit():
            continue
        year = int(row[0])
        if not 2010<=year<=2026:
            continue
        name = clean(row[4])
        pair = key(clean(row[3]), name)
        if pair not in known:
            pair = key(clean(row[3]), re.sub(r' (?:2WD|4WD|AWD|FWD|RWD)$','', name, flags=re.I))
        if pair not in known:
            continue
        make, model = known[pair]
        drive = {'F':'Передний', 'R':'Задний', '4':'Полный', 'A':'Полный'}.get(clean(row[17]), '')
        power, liters = number(row[10],2500), number(row[7],12)
        if not power and not liters:
            continue
        facts = (make,model,name,liters,power,clean(row[13]),number(row[15],15),drive)
        grouped[facts].add(year)

with (root/'data/epa.csv').open('w', newline='') as file:
    writer = csv.writer(file,lineterminator='\n')
    writer.writerow(['make','model','code','designation','liters','hp','gearbox','gears','drive','years'])
    for facts,years in sorted(grouped.items()):
        code = 'epa-' + hashlib.sha256('|'.join(facts).encode()).hexdigest()[:20]
        writer.writerow([*facts[:2],code,*facts[2:],'|'.join(map(str,sorted(years)))])
print(len(grouped),'configurations;',len({facts[:2] for facts in grouped}),'models')
